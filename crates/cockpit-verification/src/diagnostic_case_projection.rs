use crate::committed_gate_manifest::CommittedGateManifest;
#[path = "diagnostic_case_authority_rule.rs"]
mod authority_rule;
use crate::gate_plan::{
    GateManifest, GatePlanError, GatePlanInput, IMPACT_GATE_MANIFEST_SCHEMA_VERSION,
    NativeEvidencePlatform, NativeExecutionHost, PrePushTargetKind, load_manifest,
};
use authority_rule::diagnostic_case_authorized;
use cockpit_core::Digest;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RegisteredDiagnosticCase {
    id: String,
    native_platform: NativeEvidencePlatform,
    package: String,
    target_kind: PrePushTargetKind,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    test_target: String,
    exact_test: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    canonical_pre_push: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    canonical_gate: Option<String>,
}

#[derive(Clone, Copy)]
pub struct DiagnosticCaseRequest<'a> {
    id: &'a str,
    exact: &'a str,
    platform: NativeEvidencePlatform,
}

#[derive(Debug, Eq, PartialEq)]
pub enum SelectionError {
    InvalidManifest,
    GrantMissing,
    CaseMissing,
    GrantMismatch,
    WrongNativeHost,
    StaleCanonicalBinding,
}

pub struct DiagnosticCaseSelection {
    argv: Vec<String>,
    suite_label: String,
    selection_digest: Digest,
}

fn identifier(text: &str) -> bool {
    !text.is_empty()
        && text.as_bytes()[0].is_ascii_alphanumeric()
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

fn exact_name(text: &str) -> bool {
    text.len() <= 512 && text.split("::").all(identifier)
}

impl<'a> DiagnosticCaseRequest<'a> {
    pub fn platform(self) -> NativeEvidencePlatform {
        self.platform
    }

    pub fn exact_native(
        id: &'a str,
        exact: &'a str,
        platform: NativeEvidencePlatform,
    ) -> Option<Self> {
        (id.len() <= 96 && identifier(id) && exact_name(exact)).then_some(Self {
            id,
            exact,
            platform,
        })
    }
}

impl DiagnosticCaseSelection {
    pub fn arguments(&self) -> &[String] {
        &self.argv
    }
    pub fn digest(&self) -> &str {
        self.selection_digest.as_str()
    }
    pub fn suite_label(&self) -> &str {
        &self.suite_label
    }
}

impl RegisteredDiagnosticCase {
    pub fn request(&self) -> DiagnosticCaseRequest<'_> {
        DiagnosticCaseRequest {
            id: &self.id,
            exact: &self.exact_test,
            platform: self.native_platform,
        }
    }

    fn is_request(&self, request: DiagnosticCaseRequest<'_>) -> bool {
        self.id == request.id
            && self.exact_test == request.exact
            && self.native_platform == request.platform
    }

    fn is_valid(&self) -> bool {
        identifier(&self.id)
            && self.id.len() <= 96
            && identifier(&self.package)
            && exact_name(&self.exact_test)
            && match self.target_kind {
                PrePushTargetKind::Library => self.test_target.is_empty(),
                PrePushTargetKind::Binary | PrePushTargetKind::IntegrationTest => {
                    identifier(&self.test_target)
                }
                PrePushTargetKind::NativeGovernanceEventMetadata => false,
            }
            && !(self.canonical_pre_push.is_some() && self.canonical_gate.is_some())
            && self.canonical_pre_push.as_deref().is_none_or(identifier)
            && self.canonical_gate.as_deref().is_none_or(identifier)
    }

    fn command(&self) -> Result<(Vec<String>, String), SelectionError> {
        let mut argv = vec!["test", "--locked", "--offline", "-j1", "-p", &self.package];
        let label = match self.target_kind {
            PrePushTargetKind::Library => {
                argv.push("--lib");
                "unittests src/lib.rs".into()
            }
            PrePushTargetKind::Binary => {
                argv.extend(["--bin", &self.test_target]);
                format!("unittests src/bin/{}.rs", self.test_target)
            }
            PrePushTargetKind::IntegrationTest => {
                argv.extend(["--test", &self.test_target]);
                format!("tests/{}.rs", self.test_target)
            }
            PrePushTargetKind::NativeGovernanceEventMetadata => {
                return Err(SelectionError::StaleCanonicalBinding);
            }
        };
        argv.extend(["--", "--exact", "--test-threads=1", &self.exact_test]);
        Ok((argv.into_iter().map(str::to_owned).collect(), label))
    }
}

pub(crate) fn validate_registered_cases(manifest: &GateManifest) -> Result<(), GatePlanError> {
    let mut ids = BTreeSet::new();
    let mut selectors = BTreeSet::new();
    for row in &manifest.diagnostic_cases {
        if manifest.schema_version != IMPACT_GATE_MANIFEST_SCHEMA_VERSION
            || !row.is_valid()
            || !ids.insert(&row.id)
            || !selectors.insert((
                row.native_platform.as_os(),
                &row.package,
                row.target_kind as u8,
                &row.test_target,
                &row.exact_test,
            ))
        {
            return Err(GatePlanError::Manifest(format!(
                "invalid or duplicate diagnostic case {}",
                row.id
            )));
        }
    }
    Ok(())
}

pub fn select_committed_diagnostic_case(
    request: DiagnosticCaseRequest<'_>,
    controller: &CommittedGateManifest,
    candidate: &CommittedGateManifest,
    binding: DiagnosticSourceBinding<'_>,
    native: NativeExecutionHost,
) -> Result<DiagnosticCaseSelection, SelectionError> {
    let native_matches = request.platform.as_os() == native.os();
    if !native_matches {
        return Err(SelectionError::WrongNativeHost);
    }
    let expected =
        load_manifest(controller.bytes()).map_err(|_| SelectionError::InvalidManifest)?;
    let actual = load_manifest(candidate.bytes()).map_err(|_| SelectionError::InvalidManifest)?;
    let observed_grant = expected
        .diagnostic_cases
        .iter()
        .find(|row| row.is_request(request));
    let observed_case = actual
        .diagnostic_cases
        .iter()
        .find(|row| row.is_request(request));
    let grant = observed_grant.ok_or(SelectionError::GrantMissing)?;
    let case = observed_case.ok_or(SelectionError::CaseMissing)?;
    let equal_scope = grant == case;
    if !equal_scope {
        return Err(SelectionError::GrantMismatch);
    }
    let controller_manifest = Digest::sha256_bytes(controller.bytes());
    let candidate_manifest = Digest::sha256_bytes(candidate.bytes());
    let grant_link = verify_canonical_binding(
        &expected,
        grant,
        binding.controller_commit,
        binding.controller_commit,
        &controller_manifest,
        native,
    );
    let candidate_link = verify_canonical_binding(
        &actual,
        case,
        binding.candidate_commit,
        binding.merge_base,
        &candidate_manifest,
        native,
    );
    if !diagnostic_case_authorized!(
        observed_grant.is_some(),
        observed_case.is_some(),
        equal_scope,
        native_matches,
        grant_link.is_ok() && candidate_link.is_ok()
    ) {
        return Err(SelectionError::StaleCanonicalBinding);
    }
    let plan_receipt = candidate_link?;
    let (argv, suite_label) = case.command()?;
    let facts = serde_json::json!({
        "kind": "diagnostic_case_selection",
        "controllerCommit": binding.controller_commit,
        "controllerManifest": controller_manifest,
        "controllerBlob": controller.entry().oid(),
        "sourceCommit": binding.candidate_commit,
        "sourceTree": binding.candidate_tree,
        "manifest": candidate_manifest,
        "manifestBlob": candidate.entry().oid(),
        "plan": plan_receipt,
        "registeredScope": case,
        "argv": argv,
    });
    let selection_digest = Digest::sha256_bytes(
        &serde_json::to_vec(&facts).map_err(|_| SelectionError::InvalidManifest)?,
    );
    Ok(DiagnosticCaseSelection {
        argv,
        suite_label,
        selection_digest,
    })
}

pub struct DiagnosticSourceBinding<'a> {
    pub controller_commit: &'a str,
    pub candidate_commit: &'a str,
    pub candidate_tree: &'a str,
    pub merge_base: &'a str,
}

fn verify_canonical_binding(
    manifest: &GateManifest,
    case: &RegisteredDiagnosticCase,
    source: &str,
    base: &str,
    manifest_digest: &Digest,
    native: NativeExecutionHost,
) -> Result<String, SelectionError> {
    let input = GatePlanInput {
        head_revision: source.into(),
        base_revision: base.into(),
        stage: "pre_ci".into(),
        risk: "normal".into(),
        manifest_digest: manifest_digest.to_string(),
        ..GatePlanInput::default()
    };
    let plan = crate::gate_plan::plan_gate_route(manifest, &input)
        .map_err(|_| SelectionError::StaleCanonicalBinding)?;
    if let Some(id) = &case.canonical_pre_push {
        let matches = manifest
            .pre_push_regressions
            .iter()
            .filter(|row| {
                &row.id == id
                    && row.package == case.package
                    && row.test_target == case.test_target
                    && row.target_kind == case.target_kind
                    && row.manifest_path.is_none()
                    && row.can_execute_on(native)
                    && row
                        .exact_tests
                        .iter()
                        .filter(|name| *name == &case.exact_test)
                        .count()
                        == 1
            })
            .count();
        if matches != 1 {
            return Err(SelectionError::StaleCanonicalBinding);
        }
    }
    if let Some(id) = &case.canonical_gate {
        let once = |rows: &[String]| rows.iter().filter(|item| *item == id).count() == 1;
        let gate = manifest
            .gates
            .iter()
            .find(|gate| &gate.id == id)
            .ok_or(SelectionError::StaleCanonicalBinding)?;
        let split = gate
            .command
            .iter()
            .position(|arg| arg == "--")
            .ok_or(SelectionError::StaleCanonicalBinding)?;
        let prefix = &gate.command[..split];
        let selectors = &gate.command[split + 1..];
        let binds_pair = |flag: &str, value: &str| {
            prefix
                .windows(2)
                .filter(|args| args[0] == flag && args[1] == value)
                .count()
                == 1
        };
        let unique = |flag: &str| prefix.iter().filter(|arg| *arg == flag).count() == 1;
        let target = match case.target_kind {
            PrePushTargetKind::Library => unique("--lib"),
            PrePushTargetKind::Binary => unique("--bin") && binds_pair("--bin", &case.test_target),
            PrePushTargetKind::IntegrationTest => {
                unique("--test") && binds_pair("--test", &case.test_target)
            }
            PrePushTargetKind::NativeGovernanceEventMetadata => false,
        };
        if prefix.first().is_none_or(|arg| arg != "cargo")
            || prefix.get(1).is_none_or(|arg| arg != "test")
            || !unique("-p")
            || !binds_pair("-p", &case.package)
            || !target
            || gate
                .native_evidence
                .iter()
                .filter(|native| native.platform == case.native_platform)
                .count()
                != 1
            || !once(&plan.required_gate_ids)
            || !once(&plan.execution_order)
            || selectors.iter().filter(|arg| *arg == "--exact").count() != 1
            || selectors
                .iter()
                .filter(|arg| *arg == &case.exact_test)
                .count()
                != 1
            || gate.command.iter().any(|arg| {
                matches!(
                    arg.as_str(),
                    "--list"
                        | "--no-run"
                        | "--ignored"
                        | "--include-ignored"
                        | "--workspace"
                        | "--all"
                        | "--all-targets"
                        | "--package"
                ) || arg.starts_with("--manifest-path")
                    || arg.starts_with("--package=")
                    || (arg != "-p" && arg.starts_with("-p"))
            })
        {
            return Err(SelectionError::StaleCanonicalBinding);
        }
    }
    Ok(plan.receipt_digest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::committed_gate_manifest::{CommittedGateManifestEntry, REGISTERED_GATE_PATH};

    #[test]
    fn candidate_changes_cannot_enroll_or_retarget_their_own_diagnostic() {
        let manifest = |id: &str, package: &str, exact: &str| {
            let body = serde_json::to_vec(&serde_json::json!({
                "schemaVersion": 3,
                "gates": [{"id":"ci_fixture","category":"ci","command":["cargo","test","--locked"],"impactInputs":["tests/**"]}],
                "diagnosticCases": [{"id":id,"package":package,"nativePlatform":"linux","targetKind":"integration_test","testTarget":"a","exactTest":exact}]
            })).unwrap();
            let row = format!(
                "100644 blob {} {}\t{REGISTERED_GATE_PATH}\0",
                "1".repeat(40),
                body.len()
            );
            CommittedGateManifestEntry::parse_ls_tree(&row)
                .unwrap()
                .read_bytes(|_, _| Ok(body))
                .unwrap()
        };
        let grant = manifest("approved", "owned", "registered");
        let native = NativeExecutionHost::from_target_facts("linux", "x86_64", true);
        let a = "a".repeat(40);
        let b = "b".repeat(40);
        let selection = |candidate: &CommittedGateManifest, id, name| {
            select_committed_diagnostic_case(
                DiagnosticCaseRequest::exact_native(id, name, NativeEvidencePlatform::Linux)
                    .unwrap(),
                &grant,
                candidate,
                DiagnosticSourceBinding {
                    controller_commit: &a,
                    candidate_commit: &b,
                    candidate_tree: &b,
                    merge_base: &a,
                },
                native,
            )
        };
        assert!(selection(&grant, "approved", "registered").is_ok());
        assert!(matches!(
            selection(
                &manifest("extra", "owned", "registered"),
                "extra",
                "registered"
            ),
            Err(SelectionError::GrantMissing)
        ));
        assert!(matches!(
            selection(
                &manifest("approved", "different", "registered"),
                "approved",
                "registered"
            ),
            Err(SelectionError::GrantMismatch)
        ));
        assert!(matches!(
            selection(
                &manifest("approved", "owned", "revised"),
                "approved",
                "revised"
            ),
            Err(SelectionError::GrantMissing)
        ));
        assert!(matches!(
            selection(
                &manifest("approved", "owned", "revised"),
                "approved",
                "registered"
            ),
            Err(SelectionError::CaseMissing)
        ));
    }
}
