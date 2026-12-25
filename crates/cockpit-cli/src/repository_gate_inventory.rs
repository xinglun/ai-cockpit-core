use anyhow::{Context, Result, bail, ensure};
use clap::Parser;
use cockpit_core::Digest;
use cockpit_verification::gate_plan::{
    GATE_PLAN_SCHEMA_VERSION, GateDefinition, GateManifest, GatePlan,
    IMPACT_GATE_MANIFEST_SCHEMA_VERSION, IMPACT_GATE_PLAN_SCHEMA_VERSION, RUNTIME_SHADOW_GATE_ID,
    full_gate_inventory, validate_manifest_wire_fields,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf, absolute};

use crate::repository_gate_report::write_report_bytes_atomically;
use crate::workspace_package_runner::development_json::{compact_bytes, report_bytes};

mod candidate;

pub(crate) fn resolve_shadow_command(arguments: impl IntoIterator<Item = OsString>) -> Result<()> {
    candidate::resolve_shadow_command(arguments)
}

#[cfg(any(target_os = "linux", windows))]
pub(crate) use candidate::shadow_command;

#[cfg(windows)]
pub(crate) fn validate_hosted_registration(manifest: &GateManifest) -> Result<()> {
    ensure!(
        manifest == &parse_manifest(candidate::REGISTERED_GATES)?,
        "Windows hosted gates require the manifest registered with this Runtime"
    );
    Ok(())
}
mod cli_workflow_inventory;
pub(crate) struct FormalDecisionCoverage {
    pub gates: &'static [(&'static str, &'static str)],
    pub family: &'static str,
    pub root: &'static str,
    pub source: &'static str,
    pub negative: &'static str,
    pub cfg: &'static str,
    pub negative_spec: (&'static str, &'static str),
    pub assertion: &'static str,
    pub positive_fn: &'static str,
    pub negative_fn: &'static str,
}

pub(crate) fn validate_formal_decision_coverage(
    root: &Path,
    manifest: &GateManifest,
    need: &FormalDecisionCoverage,
) -> Result<()> {
    for (id, selector) in need.gates {
        ensure!(
            manifest.pre_push_regressions.iter().any(|row| {
                row.id == *id && row.exact_tests.iter().any(|test| test == selector)
            }),
            "missing formal preflight native selector: {id} / {selector}"
        );
    }
    cli_workflow_inventory::formal_registration::require_decision(root, need)
}

mod coordination_listing;
mod historical_artifact_handoff;
pub(crate) use coordination_listing::{
    COMMAND as COORDINATION_PROCESS_GATE_COMMAND, GATE_ID as COORDINATION_PROCESS_GATE_ID,
};
pub(crate) mod preflight;
mod production_registration;
mod release_receipt_custody;
use crate::local_repository_gates::impact_handoff_rule::exact_native_eq;
use release_receipt_custody::{
    ReleaseReceiptMismatch, release_receipt_mismatch, validate_release_receipt,
};
mod workflow_registration;

const FAILURE_CODE: &str = "gate_runner_preflight_failed";
const REMEDIATION: &str =
    "repair the route, manifest, Contract, or bound evidence before rerunning";

#[derive(Parser)]
#[command(name = "ai-cockpit __repository-gate-inventory")]
struct Options {
    #[arg(long)]
    manifest: PathBuf,
    #[arg(long)]
    report: PathBuf,
    #[arg(long, requires = "candidate_head")]
    candidate_receipt: Option<PathBuf>,
    #[arg(long, requires = "candidate_receipt")]
    candidate_head: Option<String>,
    #[arg(long, requires = "candidate_receipt")]
    candidate_repository: Option<PathBuf>,
}

fn read_candidate_receipt(path: &Path) -> Result<GatePlan> {
    let bytes = fs::read(path).context("unable to read candidate route receipt")?;
    serde_json::from_slice(&bytes).context("invalid candidate route receipt")
}

fn validate_candidate_receipt(
    plan: &GatePlan,
    head: &str,
    manifest_digest: &Digest,
    manifest: &GateManifest,
    required: &[String],
    order: &[String],
) -> Result<()> {
    let expected_schema = match manifest.schema_version {
        2 => GATE_PLAN_SCHEMA_VERSION,
        IMPACT_GATE_MANIFEST_SCHEMA_VERSION => IMPACT_GATE_PLAN_SCHEMA_VERSION,
        _ => bail!("candidate gate manifest has an unsupported schemaVersion"),
    };
    let (mismatch, digest_validation) = validate_release_receipt!(
        release_receipt_mismatch!(
            compare: exact_native_eq,
            schema: plan.schema_version => expected_schema,
            kind: plan.kind => "repository_quality_route",
            manifest: plan.manifest_digest => manifest_digest.as_str(),
            revision: plan.head_revision => head,
            stage: plan.stage => "release",
            required: plan.required_gate_ids => required,
            order: plan.execution_order => order,
        ),
        plan.validate_receipt_digest()
    );
    match mismatch {
        Some(ReleaseReceiptMismatch::SchemaOrKind) => {
            bail!("candidate route receipt has an unsupported schemaVersion or kind")
        }
        Some(ReleaseReceiptMismatch::Manifest) => {
            bail!("candidate route manifestDigest does not match the candidate gate manifest")
        }
        Some(ReleaseReceiptMismatch::Revision) => {
            bail!("candidate route headRevision does not match the candidate commit")
        }
        Some(ReleaseReceiptMismatch::Stage) => bail!("candidate route must be a release route"),
        Some(ReleaseReceiptMismatch::Inventory) => {
            bail!(
                "candidate route requiredGateIds or executionOrder differs from the gate inventory"
            )
        }
        None => {}
    }
    digest_validation
        .context("candidate route receiptDigest validation was not observed")?
        .context("candidate route receiptDigest does not match its contents")?;
    Ok(())
}

pub(crate) fn validate_release_execution_receipt(
    repository: &Path,
    plan: &GatePlan,
    head: &str,
) -> Result<()> {
    let path = crate::local_repository_gates::resolve_repo_file(
        repository,
        Path::new("tests/ci/repository_gate_manifest.json"),
        "release gate inventory",
    )?;
    let bytes = fs::read(path).context("read release gate inventory")?;
    let manifest = parse_manifest(&bytes)?;
    let (required, order) = full_gate_inventory(&manifest)?;
    validate_candidate_receipt(
        plan,
        head,
        &Digest::sha256_bytes(&bytes),
        &manifest,
        &required,
        &order,
    )
}

pub(crate) fn parse_manifest(bytes: &[u8]) -> Result<GateManifest> {
    let object: Value = serde_json::from_slice(bytes).context("unable to load gate manifest")?;
    validate_manifest_wire_fields(&object)?;
    if let Some(gates) = object["gates"].as_array() {
        for (index, gate) in gates.iter().enumerate() {
            for (key, allow_empty) in [("covers", false), ("impactInputs", true)] {
                if let Some(list) = gate.get(key)
                    && !list.as_array().is_some_and(|items| {
                        (allow_empty || !items.is_empty())
                            && items.iter().all(|item| {
                                item.as_str().is_some_and(|name| !name.trim().is_empty())
                            })
                    })
                {
                    let required_list = if allow_empty {
                        "a list"
                    } else {
                        "a non-empty list"
                    };
                    bail!("gates[{index}].{key} must be {required_list} of non-empty strings");
                }
            }
        }
    }
    let manifest: GateManifest =
        serde_json::from_value(object).context("invalid gate manifest fields")?;
    for gate in &manifest.gates {
        ensure!(
            crate::cargo_test_evidence::exact_selector_registered(&gate.command),
            "{}: exact Cargo test must register its harness selector after --",
            gate.id
        );
    }
    Ok(manifest)
}

fn inventory(options: &Options) -> Result<Value> {
    let bytes = if let Some(repo) = &options.candidate_repository {
        candidate::read_checkout_manifest(repo, Some(&options.manifest))?
    } else {
        fs::read(&options.manifest).context("unable to load gate manifest")?
    };
    let manifest = parse_manifest(&bytes)?;
    let (required, execution_order) = full_gate_inventory(&manifest)?;
    let manifest_digest = Digest::sha256_bytes(&bytes);
    let mut route = json!({
        "manifestDigest": manifest_digest,
        "requiredGateIds": required,
        "executionOrder": execution_order,
    });
    if std::env::var("AI_COCKPIT_RETURN_RUNTIME_SHADOW_GATE_ID").as_deref() == Ok("1") {
        route["runtimeShadowGateId"] = json!(
            execution_order
                .iter()
                .find(|id| id.as_str() == RUNTIME_SHADOW_GATE_ID)
        );
    }
    if let Some(path) = options.candidate_receipt.as_deref() {
        let head = options
            .candidate_head
            .as_deref()
            .context("candidate route receipt requires the candidate head")?;
        let plan = read_candidate_receipt(path)?;
        validate_candidate_receipt(
            &plan,
            head,
            &manifest_digest,
            &manifest,
            &required,
            &execution_order,
        )?;
        if let Some(repository) = &options.candidate_repository {
            let _ = candidate::validate_checkout(repository, &bytes, &manifest, &plan)?;
        }
        route["receiptDigest"] = plan.receipt_digest.into();
    }
    let by_id = manifest
        .gates
        .iter()
        .map(|gate| (gate.id.as_str(), gate))
        .collect::<BTreeMap<_, _>>();
    let selected = execution_order
        .iter()
        .map(|id| {
            let gate = by_id[id.as_str()];
            let mut entry = gate_entry(gate);
            if options.candidate_receipt.is_some() {
                entry["candidateDeferral"] = json!(gate.candidate_deferral());
            }
            entry
        })
        .collect::<Vec<_>>();
    Ok(json!({
        "executionOrder": execution_order,
        "gates": selected,
        "launchedGateIds": [],
        "reusedGateIds": [],
        "route": route,
        "schemaVersion": 2,
        "state": "listed",
    }))
}

pub(crate) fn gate_entry(gate: &GateDefinition) -> Value {
    let mut entry = json!({
        "category": gate.category,
        "command": gate.command,
        "dependsOn": gate.depends_on,
        "id": gate.id,
        "state": "listed",
    });
    if let Some(covers) = &gate.covers {
        entry["covers"] = json!(covers);
    }
    entry
}

fn write_inventory(options: Options) -> Result<i32> {
    let path = absolute(&options.report)?;
    match inventory(&options) {
        Ok(value) => {
            write_report_bytes_atomically(&path, &report_bytes(&value)?)?;
            Ok(0)
        }
        Err(error) => {
            let report = json!({
                "failureMessage": format!("{error:#}"),
                "failurePhase": "preflight",
                "failureRoots": [{
                    "code": FAILURE_CODE,
                    "gateId": "preflight",
                    "remediation": REMEDIATION,
                    "stage": "preflight",
                }],
                "gates": [],
                "launchedGateIds": [],
                "route": {},
                "schemaVersion": 2,
                "state": "failed",
            });
            write_report_bytes_atomically(&path, &report_bytes(&report)?)?;
            let diagnostic = json!({
                "state": "failed",
                "failureCode": FAILURE_CODE,
                "remediation": REMEDIATION,
            });
            std::io::stderr().write_all(&compact_bytes(&diagnostic)?)?;
            Ok(1)
        }
    }
}

#[derive(Parser)]
#[command(name = "ai-cockpit __repository-gate-inventory coverage")]
struct CoverageOptions {
    #[arg(long)]
    repo: PathBuf,
    #[arg(long)]
    manifest: PathBuf,
    #[arg(long)]
    historical_script: Vec<OsString>,
}

fn discover_tests(root: &Path, directory: &Path, required: &mut BTreeSet<OsString>) -> Result<()> {
    if !directory.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_name().as_encoded_bytes().ends_with(b"_test.sh") {
            required.insert(path.strip_prefix(root)?.as_os_str().to_owned());
        }
        if entry.file_type()?.is_dir() {
            discover_tests(root, &path, required)?;
        }
    }
    Ok(())
}

const RELEASE_WORKFLOW_POLICY_COMMAND: &[&str] = &[
    "cargo",
    "run",
    "--quiet",
    "--locked",
    "-p",
    "cockpit-cli",
    "--bin",
    "cockpit-release",
    "--",
    "workflow-source-policy",
    "--workflow",
    ".github/workflows/release.yml",
];

fn uses_native_release_workflow_policy(manifest: &GateManifest) -> bool {
    manifest.gates.iter().any(|gate| {
        gate.id == "release_workflow_policy"
            && gate
                .command
                .iter()
                .map(String::as_str)
                .eq(RELEASE_WORKFLOW_POLICY_COMMAND.iter().copied())
    })
}

fn check_coverage(options: CoverageOptions) -> Result<()> {
    let manifest: GateManifest = serde_json::from_slice(&fs::read(options.manifest)?)?;
    let native_release_policy = uses_native_release_workflow_policy(&manifest);
    let docs = manifest.gates.iter().any(|gate| {
        gate.id == cockpit_verification::gate_plan::DOCUMENTATION_ACCEPTANCE_ID
            && gate
                .command
                .iter()
                .map(String::as_str)
                .eq(cockpit_verification::gate_plan::DOCUMENTATION_ACCEPTANCE_COMMAND)
    });
    ensure!(docs, "unregistered repository gate: docs_acceptance");
    let mut registered = options
        .historical_script
        .into_iter()
        .collect::<BTreeSet<_>>();
    for gate in manifest.gates {
        if let Some(program) = gate.command.first() {
            registered.insert(OsString::from(program));
            if matches!(program.as_str(), "python" | "python3")
                && let Some(script) = gate.command.get(1)
            {
                registered.insert(OsString::from(script));
            }
        }
        registered.extend(gate.covers.into_iter().flatten().map(OsString::from));
    }
    let mut required = BTreeSet::new();
    if !native_release_policy {
        required.insert(OsString::from("tests/release/workflow_policy.sh"));
    }
    discover_tests(&options.repo, &options.repo.join("tests"), &mut required)?;
    let missing = required.difference(&registered).collect::<Vec<_>>();
    if !missing.is_empty() {
        bail!("unregistered repository gates: {missing:?}");
    }
    Ok(())
}

#[derive(Parser)]
#[command(name = "ai-cockpit __repository-gate-inventory source-assertions")]
struct SourceAssertionsOptions {
    #[arg(long)]
    manifest: PathBuf,
    #[arg(long)]
    coordination_listing: bool,
    #[arg(long)]
    production_registration_repo: Option<PathBuf>,
}

fn check_source_assertions(options: &SourceAssertionsOptions) -> Result<()> {
    let source: Value = serde_json::from_slice(&fs::read(&options.manifest)?)?;
    let historical = source["schemaVersion"].as_u64() == Some(2);
    if !historical
        && source["schemaVersion"].as_u64() != Some(u64::from(IMPACT_GATE_MANIFEST_SCHEMA_VERSION))
    {
        bail!("unsupported gate manifest schemaVersion");
    }
    validate_manifest_wire_fields(&source)?;
    let profiles = json!(["light", "standard", "strict"]);
    if historical && source["profileOrder"] != profiles {
        bail!("manifest profileOrder must be light, standard, strict");
    }
    let gates = source["gates"]
        .as_array()
        .context("manifest gates must be an array")?;
    let ids = gates
        .iter()
        .map(|gate| gate["id"].as_str().context("gate ID must be a string"))
        .collect::<Result<Vec<_>>>()?;
    let commands = gates
        .iter()
        .map(|gate| {
            gate["command"]
                .as_array()
                .context("gate command must be an array")
        })
        .collect::<Result<Vec<_>>>()?;
    if !ids.is_sorted() {
        bail!("gate IDs must be deterministic");
    }
    if ids.iter().collect::<BTreeSet<_>>().len() != ids.len() {
        bail!("duplicate gate ID");
    }
    if commands
        .iter()
        .enumerate()
        .any(|(index, command)| commands[..index].contains(command))
    {
        bail!("duplicate gate command");
    }
    let profiles = profiles
        .as_array()
        .expect("profileOrder literal is an array");
    if historical
        && !gates
            .iter()
            .all(|gate| profiles.contains(&gate["minimumProfile"]))
    {
        bail!("gate minimumProfile must appear in profileOrder");
    }
    if !gates.iter().all(|gate| {
        gate["impactInputs"].as_array().is_some_and(|inputs| {
            !inputs.is_empty()
                && inputs
                    .iter()
                    .all(|input| input.as_str().is_some_and(|path| !path.trim().is_empty()))
        })
    }) {
        bail!("each production gate needs an explicit impact input map");
    }
    if let Some(repo) = &options.production_registration_repo {
        production_registration::check(repo, &source)?;
        workflow_registration::check(repo)?;
        cli_workflow_inventory::check(repo, &source)?;
        cli_workflow_inventory::check_historical_artifact_handoff(repo, &source)?;
    }
    if options.coordination_listing {
        coordination_listing::check(&options.manifest, &source)?;
    }
    Ok(())
}

pub(crate) fn run(arguments: impl Iterator<Item = OsString>) -> i32 {
    let mut arguments = arguments.peekable();
    if arguments
        .peek()
        .is_some_and(|argument| argument == "candidate-format")
    {
        arguments.next();
        return candidate::run_format(arguments);
    }
    if arguments
        .peek()
        .is_some_and(|argument| argument == "source-assertions")
    {
        arguments.next();
        let command = OsString::from("ai-cockpit __repository-gate-inventory source-assertions");
        return match check_source_assertions(&SourceAssertionsOptions::parse_from(
            std::iter::once(command).chain(arguments),
        )) {
            Ok(()) => 0,
            Err(error) => {
                eprintln!("{error:#}");
                1
            }
        };
    }
    if arguments
        .peek()
        .is_some_and(|argument| argument == "coverage")
    {
        arguments.next();
        let command = OsString::from("ai-cockpit __repository-gate-inventory coverage");
        return match check_coverage(CoverageOptions::parse_from(
            std::iter::once(command).chain(arguments),
        )) {
            Ok(()) => 0,
            Err(error) => {
                eprintln!("{error:#}");
                1
            }
        };
    }
    let command = OsString::from("ai-cockpit __repository-gate-inventory");
    match write_inventory(Options::parse_from(
        std::iter::once(command).chain(arguments),
    )) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("{error:#}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cockpit_verification::gate_plan::{GatePlanInput, plan_gate_route};

    #[test]
    fn production_manifest_preserves_source_assertions_and_format_dependencies() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let manifest_path = repo.join("tests/ci/repository_gate_manifest.json");
        check_source_assertions(&SourceAssertionsOptions {
            manifest: manifest_path.clone(),
            coordination_listing: true,
            production_registration_repo: Some(repo.clone()),
        })
        .expect("production manifest source assertions and coordination listing");
        check_coverage(CoverageOptions {
            repo,
            manifest: manifest_path.clone(),
            historical_script: Vec::new(),
        })
        .expect("production manifest covers repository gate scripts");

        let manifest = parse_manifest(&fs::read(manifest_path).expect("read production manifest"))
            .expect("parse production manifest");
        let dependencies = |id| {
            &manifest
                .gates
                .iter()
                .find(|gate| gate.id == id)
                .expect("registered workspace gate")
                .depends_on
        };
        assert_eq!(
            dependencies("workspace_format"),
            dependencies("workspace_clippy")
        );
    }

    fn manifest() -> Value {
        json!({
            "gates": [
                {"category":"ci","command":["git","--version"],"id":"ci_a",
                 "minimumProfile":"light","dependsOn":["docs_b"]},
                {"category":"docs","command":["git","version"],"id":"docs_b",
                 "minimumProfile":"strict"},
                {"category":"unknown","command":["git","--help"],"id":"fallback_c",
                 "minimumProfile":"standard"}
            ],
            "pathProfiles":{"light":["docs/**"],"standard":["src/**"],"strict":[".github/**"]},
            "profileOrder":["light","standard","strict"],
            "releaseOwnedPatterns":["release/**"],
            "schemaVersion":2,
            "stageFloors":{"task":"light","pre_ci":"light","pull_request":"light",
                           "merge":"standard","release":"strict"},
            "unknownProfile":"strict"
        })
    }

    #[test]
    fn manifest_rejects_exact_cargo_test_without_a_harness_selector() {
        let mut source = manifest();
        source["gates"][0]["command"] =
            json!(["cargo", "test", "--test", "suite", "case", "--", "--exact"]);
        let error = parse_manifest(&serde_json::to_vec(&source).unwrap()).unwrap_err();
        assert!(error.to_string().contains("ci_a"));
        assert!(error.to_string().contains("harness selector"));
        source["gates"][0]["command"] =
            json!(["cargo", "test", "--test", "suite", "--", "--exact", "case"]);
        assert!(parse_manifest(&serde_json::to_vec(&source).unwrap()).is_ok());
    }

    #[test]
    fn only_the_exact_native_release_policy_replaces_the_historical_route() {
        let root = tempfile::tempdir().expect("create coverage fixture");
        let path = root.path().join("manifest.json");
        let check = || {
            check_coverage(CoverageOptions {
                repo: root.path().to_owned(),
                manifest: path.clone(),
                historical_script: Vec::new(),
            })
        };
        let mut data = manifest();
        data["gates"][0]["id"] = json!("release_workflow_policy");
        data["gates"][0]["command"] = json!(RELEASE_WORKFLOW_POLICY_COMMAND);
        data["gates"][1]["id"] = json!("docs_acceptance");
        data["gates"][1]["command"] =
            json!(cockpit_verification::gate_plan::DOCUMENTATION_ACCEPTANCE_COMMAND);
        fs::write(&path, serde_json::to_vec(&data).expect("encode manifest"))
            .expect("write manifest");
        assert!(check().is_ok());
        data["gates"][0]["command"][9] = json!("different-policy");
        fs::write(&path, serde_json::to_vec(&data).expect("encode manifest"))
            .expect("write manifest");
        assert!(
            check()
                .expect_err("wrong native command must not count as coverage")
                .to_string()
                .contains("tests/release/workflow_policy.sh")
        );
    }

    #[test]
    fn coverage_discovers_tests_and_requires_exact_registration() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let separator = std::path::MAIN_SEPARATOR_STR;
        let test_script = "tests/ci/nested/sample_test.sh".replace("/", separator);
        fs::create_dir_all(root.join("tests/ci/nested")).unwrap();
        fs::write(root.join(&test_script), "").unwrap();
        let path = root.join("manifest.json");
        let check = |covers: &[&str]| {
            let mut data = manifest();
            data["gates"][0]["covers"] = json!(covers);
            data["gates"][1]["id"] = json!("docs_acceptance");
            data["gates"][1]["command"] =
                json!(cockpit_verification::gate_plan::DOCUMENTATION_ACCEPTANCE_COMMAND);
            data["gates"][1]["covers"] = json!(["tests/release/workflow_policy.sh"]);
            fs::write(&path, serde_json::to_vec(&data).unwrap()).unwrap();
            check_coverage(CoverageOptions {
                repo: root.to_owned(),
                manifest: path.clone(),
                historical_script: Vec::new(),
            })
        };

        let expected = format!("unregistered repository gates: [{test_script:?}]");
        assert_eq!(check(&[]).unwrap_err().to_string(), expected);
        assert_eq!(
            check(&[&format!(".{separator}{test_script}")])
                .unwrap_err()
                .to_string(),
            expected
        );
        assert_eq!(
            check(&[&"tests/ci//nested/sample_test.sh".replace("/", separator)])
                .unwrap_err()
                .to_string(),
            expected
        );
        check(&[&test_script]).unwrap();
    }

    #[test]
    fn inventory_binds_original_manifest_bytes_and_never_launches_commands() {
        let directory = tempfile::tempdir().unwrap();
        let options = Options {
            manifest: directory.path().join("manifest.json"),
            report: directory.path().join("output/listed.json"),
            candidate_receipt: None,
            candidate_head: None,
            candidate_repository: None,
        };
        let mut manifest = manifest();
        manifest["gates"][0]["impactInputs"] = json!([]);
        let bytes = serde_json::to_vec_pretty(&manifest).unwrap();
        fs::write(&options.manifest, &bytes).unwrap();
        let report = inventory(&options).unwrap();
        assert_eq!(report["state"], "listed");
        assert_eq!(
            report["route"]["manifestDigest"],
            Digest::sha256_bytes(&bytes).to_string()
        );
        assert!(report["route"].get("selectedProfile").is_none());
        assert_eq!(
            report["route"]["requiredGateIds"],
            json!(["ci_a", "docs_b", "fallback_c"])
        );
        assert_eq!(
            report["executionOrder"],
            json!(["docs_b", "ci_a", "fallback_c"])
        );
        assert_eq!(report["gates"][1]["command"], json!(["git", "--version"]));
        assert_eq!(report["gates"][1]["dependsOn"], json!(["docs_b"]));
        assert!(report["gates"][1].get("candidateDeferral").is_none());
        assert_eq!(report["launchedGateIds"], json!([]));
        assert_eq!(report["reusedGateIds"], json!([]));
        assert!(report["route"].get("receiptDigest").is_none());
        assert_eq!(write_inventory(options).unwrap(), 0);
        assert_eq!(
            fs::read(directory.path().join("output/listed.json")).unwrap(),
            report_bytes(&report).unwrap(),
        );
    }

    #[test]
    fn candidate_inventory_checks_receipt_identity_and_uses_canonical_gate_order() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let receipt = root.join("route.json");
        let head = "1".repeat(40);
        let mut options = Options {
            manifest: root.join("manifest.json"),
            report: root.join("listed.json"),
            candidate_receipt: Some(receipt.clone()),
            candidate_head: Some(head.clone()),
            candidate_repository: None,
        };
        let bytes = serde_json::to_vec(&manifest()).unwrap();
        fs::write(&options.manifest, &bytes).unwrap();
        let manifest = serde_json::from_slice(&bytes).unwrap();
        let plan = plan_gate_route(
            &manifest,
            &GatePlanInput {
                base_revision: "2".repeat(40),
                head_revision: head.clone(),
                stage: "release".into(),
                risk: "high".into(),
                manifest_digest: Digest::sha256_bytes(&bytes).to_string(),
                ..GatePlanInput::default()
            },
        )
        .unwrap();
        fs::write(&receipt, serde_json::to_vec(&plan).unwrap()).unwrap();
        let report = inventory(&options).expect("candidate manifest and receipt match");
        assert_eq!(
            report["gates"][0].get("candidateDeferral"),
            Some(&Value::Null)
        );
        assert_eq!(
            report["executionOrder"],
            json!(["docs_b", "ci_a", "fallback_c"])
        );
        assert_eq!(report["route"]["receiptDigest"], json!(plan.receipt_digest));
        assert_eq!(report["launchedGateIds"], json!([]));

        options.candidate_head = Some("3".repeat(40));
        assert!(
            inventory(&options)
                .unwrap_err()
                .to_string()
                .contains("headRevision")
        );
        options.candidate_head = Some(head);

        let mut reordered = plan.clone();
        reordered.execution_order.reverse();
        fs::write(&receipt, serde_json::to_vec(&reordered).unwrap()).unwrap();
        assert!(
            inventory(&options)
                .unwrap_err()
                .to_string()
                .contains("executionOrder")
        );

        let mut invalid_digest = plan;
        invalid_digest.receipt_digest = Digest::sha256_bytes(b"different receipt").to_string();
        fs::write(&receipt, serde_json::to_vec(&invalid_digest).unwrap()).unwrap();
        assert!(
            inventory(&options)
                .unwrap_err()
                .to_string()
                .contains("receiptDigest")
        );
    }

    #[test]
    fn release_executor_binds_route_schema_to_the_registered_manifest() {
        let directory = tempfile::tempdir().unwrap();
        let repository = directory.path().canonicalize().unwrap();
        let path = repository.join("tests/ci/repository_gate_manifest.json");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut source = manifest();
        let historical_manifest = parse_manifest(&serde_json::to_vec(&source).unwrap()).unwrap();
        let object = source.as_object_mut().unwrap();
        for key in [
            "pathProfiles",
            "profileOrder",
            "releaseOwnedPatterns",
            "stageFloors",
            "unknownProfile",
        ] {
            object.remove(key);
        }
        source["schemaVersion"] = json!(IMPACT_GATE_MANIFEST_SCHEMA_VERSION);
        for gate in source["gates"].as_array_mut().unwrap() {
            gate.as_object_mut().unwrap().remove("minimumProfile");
        }
        let bytes = serde_json::to_vec(&source).unwrap();
        fs::write(path, &bytes).unwrap();
        let gate_manifest = parse_manifest(&bytes).unwrap();
        let head = "1".repeat(40);
        let input = GatePlanInput {
            base_revision: "2".repeat(40),
            head_revision: head.clone(),
            stage: "release".into(),
            risk: "normal".into(),
            manifest_digest: Digest::sha256_bytes(&bytes).to_string(),
            ..GatePlanInput::default()
        };
        let current = plan_gate_route(&gate_manifest, &input).unwrap();
        assert_eq!(current.schema_version, IMPACT_GATE_PLAN_SCHEMA_VERSION);
        validate_release_execution_receipt(&repository, &current, &head).unwrap();
        let historical = plan_gate_route(&historical_manifest, &input).unwrap();
        assert_eq!(current.required_gate_ids, historical.required_gate_ids);
        assert_eq!(current.execution_order, historical.execution_order);
        assert!(
            validate_release_execution_receipt(&repository, &historical, &head)
                .unwrap_err()
                .to_string()
                .contains("schemaVersion")
        );
    }

    #[test]
    fn release_executor_rejects_non_release_foreign_and_incomplete_routes() {
        let directory = tempfile::tempdir().unwrap();
        let repository = directory.path().canonicalize().unwrap();
        let path = repository.join("tests/ci/repository_gate_manifest.json");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let bytes = serde_json::to_vec(&manifest()).unwrap();
        fs::write(path, &bytes).unwrap();
        let head = "1".repeat(40);
        let plan = plan_gate_route(
            &parse_manifest(&bytes).unwrap(),
            &GatePlanInput {
                base_revision: "2".repeat(40),
                head_revision: head.clone(),
                stage: "release".into(),
                risk: "normal".into(),
                manifest_digest: Digest::sha256_bytes(&bytes).to_string(),
                ..GatePlanInput::default()
            },
        )
        .unwrap();
        validate_release_execution_receipt(&repository, &plan, &head).unwrap();

        let mut ordinary_ci_plan = plan.clone();
        ordinary_ci_plan.stage = "pre_ci".into();
        assert!(
            validate_release_execution_receipt(&repository, &ordinary_ci_plan, &head)
                .unwrap_err()
                .to_string()
                .contains("must be a release route")
        );
        assert!(
            validate_release_execution_receipt(&repository, &plan, &"3".repeat(40))
                .unwrap_err()
                .to_string()
                .contains("headRevision")
        );
        let mut wrong_required_order = plan.clone();
        wrong_required_order.required_gate_ids.reverse();
        assert!(
            validate_release_execution_receipt(&repository, &wrong_required_order, &head)
                .unwrap_err()
                .to_string()
                .contains("differs from the gate inventory")
        );
        let mut wrong_execution_order = plan.clone();
        wrong_execution_order.execution_order.reverse();
        assert!(
            validate_release_execution_receipt(&repository, &wrong_execution_order, &head)
                .unwrap_err()
                .to_string()
                .contains("differs from the gate inventory")
        );
        let mut wrong_digest = plan.clone();
        wrong_digest.receipt_digest = Digest::sha256_bytes(b"different receipt").to_string();
        assert!(
            validate_release_execution_receipt(&repository, &wrong_digest, &head)
                .unwrap_err()
                .to_string()
                .contains("receiptDigest")
        );
        for omitted in &plan.required_gate_ids {
            let mut incomplete = plan.clone();
            incomplete.required_gate_ids.retain(|id| id != omitted);
            incomplete.execution_order.retain(|id| id != omitted);
            assert!(
                validate_release_execution_receipt(&repository, &incomplete, &head)
                    .unwrap_err()
                    .to_string()
                    .contains("differs from the gate inventory"),
                "{omitted}"
            );
        }
    }

    #[test]
    fn inventory_rejects_cyclic_manifests_without_a_listed_report() {
        let directory = tempfile::tempdir().unwrap();
        let options = Options {
            manifest: directory.path().join("manifest.json"),
            report: directory.path().join("listed.json"),
            candidate_receipt: None,
            candidate_head: None,
            candidate_repository: None,
        };
        let mut invalid = manifest();
        invalid["gates"][1]["dependsOn"] = json!(["ci_a"]);
        fs::write(&options.manifest, serde_json::to_vec(&invalid).unwrap()).unwrap();
        assert_eq!(write_inventory(options).unwrap(), 1);
        let report: Value =
            serde_json::from_slice(&fs::read(directory.path().join("listed.json")).unwrap())
                .unwrap();
        assert_eq!(report["state"], "failed");
        assert_eq!(report["failureRoots"][0]["code"], FAILURE_CODE);
        assert_eq!(report["gates"], json!([]));
        assert_eq!(report["launchedGateIds"], json!([]));
        assert!(
            report["failureMessage"]
                .as_str()
                .unwrap()
                .contains("acyclic")
        );
    }
}
