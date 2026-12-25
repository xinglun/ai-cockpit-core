use std::{env, fs, path::Path, process::ExitCode};

#[path = "projection_boundary/configuration_ssot.rs"]
mod configuration_ssot;
#[path = "projection_boundary/dependency_direction.rs"]
mod dependency_direction;
#[path = "projection_boundary/module_direction.rs"]
mod module_direction;
#[path = "projection_boundary/proof_spec_guard.rs"]
mod proof_spec_guard;
#[path = "projection_boundary/ssot.rs"]
mod ssot;
#[path = "projection_boundary/workflow_projection.rs"]
mod workflow_projection;

const LOCALES: [&str; 3] = ["", ".zh-CN", ".ja"];
const WRITE_FREE_CLAIMS: [&str; 3] = [
    "never writes `.ai/`",
    "查询不会写入 `.ai/`",
    "`.ai/` に書き込まず",
];

#[derive(Clone, Copy)]
enum Boundary {
    Inspect,
    Knowledge,
}

impl Boundary {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "inspect" => Some(Self::Inspect),
            "knowledge" => Some(Self::Knowledge),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Inspect => "inspect",
            Self::Knowledge => "knowledge",
        }
    }
}

fn require(text: &str, needle: &str) -> Result<(), String> {
    if text.contains(needle) {
        Ok(())
    } else {
        Err(format!("missing {needle:?}"))
    }
}

fn inspect_source(cli: &str, projection: &str) -> Result<(), String> {
    let (_, start) = cli
        .split_once("WorkItemCommand::Inspect")
        .ok_or("missing Work Item inspect branch")?;
    let (inspect, _) = start
        .split_once("WorkItemCommand::Declare")
        .ok_or("missing end boundary for the Work Item inspect branch")?;
    require(inspect, "implementation_approach_read_only(&repo, &id)")?;
    if inspect.contains("implementation_approach(&repo, &id)") {
        return Err("inspect still calls the persisting approach API".to_owned());
    }
    require(projection, "fn implementation_approach_internal(")?;
    require(projection, "if persist {")
}

fn inspect_docs(capabilities: &str, commands: &str) -> Result<(), String> {
    require(capabilities, "`work-item inspect`")?;
    require(commands, "work-item inspect --repo")
}

fn knowledge_docs(implementation: &str, commands: &str) -> Result<(), String> {
    if WRITE_FREE_CLAIMS
        .iter()
        .any(|claim| implementation.contains(claim))
    {
        return Err("documentation still claims query is write-free".to_owned());
    }
    require(implementation, "repository-local-derived")?;
    for required in ["knowledge query", "repository-local", "projection"] {
        require(commands, required)?;
    }
    Ok(())
}

fn read(root: &Path, relative: &str) -> Result<String, String> {
    let path = root.join(relative);
    fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))
}

fn validate(root: &Path, boundary: Boundary) -> Result<(), String> {
    if matches!(boundary, Boundary::Inspect) {
        let cli = read(root, "crates/cockpit-cli/src/dispatch/command_execution.rs")?;
        let projection = read(
            root,
            "crates/cockpit-repository/src/knowledge_projection.rs",
        )?;
        inspect_source(&cli, &projection)?;
    }
    for locale in LOCALES {
        let command_path = format!("docs/reference/commands{locale}.md");
        let commands = read(root, &command_path)?;
        let (reference_path, result) = match boundary {
            Boundary::Inspect => {
                let path = format!("docs/capabilities{locale}.md");
                let capabilities = read(root, &path)?;
                (path, inspect_docs(&capabilities, &commands))
            }
            Boundary::Knowledge => {
                let path = format!("docs/reference/implementation-knowledge{locale}.md");
                let implementation = read(root, &path)?;
                (path, knowledge_docs(&implementation, &commands))
            }
        };
        result.map_err(|error| format!("{reference_path} or {command_path}: {error}"))?;
    }
    Ok(())
}

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    let (Some(mode), Some(repository)) = (args.next(), args.next()) else {
        eprintln!(
            "usage: cockpit-projection-boundary <dependencies|inspect|knowledge|ssot> REPOSITORY"
        );
        return ExitCode::from(2);
    };
    if mode == "proof-review-admission" {
        let remainder: Vec<_> = args.collect();
        let [
            registry,
            baseline,
            baseline_digest,
            ledger,
            ledger_digest,
            evidence,
            coverage,
            coverage_digest,
        ] = remainder.as_slice()
        else {
            eprintln!(
                "usage: cockpit-projection-boundary proof-review-admission REPOSITORY REGISTRY TRUSTED_BASELINE BASELINE_SHA256 TRUSTED_LEDGER LEDGER_SHA256 RAW_EVIDENCE TRUSTED_COVERAGE COVERAGE_SHA256"
            );
            return ExitCode::from(2);
        };
        let result = (|| {
            use proof_spec_guard::acceptance_guard::{AdmissionInputs, admit};
            admit(AdmissionInputs {
                repository: Path::new(&repository),
                registry: Path::new(registry),
                baseline: Path::new(baseline),
                baseline_digest: baseline_digest.to_str().ok_or("invalid baseline SHA-256")?,
                ledger: Path::new(ledger),
                ledger_digest: ledger_digest.to_str().ok_or("invalid ledger SHA-256")?,
                evidence: Path::new(evidence),
                coverage: Path::new(coverage),
                coverage_digest: coverage_digest.to_str().ok_or("invalid coverage SHA-256")?,
            })
        })();
        return match result {
            Ok(report) => {
                println!("{report}");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        };
    }
    if mode == "proof-review-status" {
        let (Some(registry), Some(ledger), Some(digest)) = (args.next(), args.next(), args.next())
        else {
            eprintln!(
                "expected registry path, review ledger directory and independently supplied ledger digest"
            );
            return ExitCode::from(2);
        };
        let evidence = args.next();
        if args.next().is_some() {
            eprintln!("unexpected proof review status argument");
            return ExitCode::from(2);
        }
        let result = (|| {
            use proof_spec_guard::{
                review_binding::{driver_bindings, object_bindings, snapshot_review},
                review_ledger::{freshness, read_ledger_index_with_evidence},
            };
            let registry = fs::read(registry).map_err(|error| error.to_string())?;
            let snapshot = snapshot_review(Path::new(&repository), &registry)?;
            let current = object_bindings(&snapshot)?;
            let previous = read_ledger_index_with_evidence(
                Path::new(&ledger),
                digest.to_str().ok_or("invalid ledger digest")?,
                evidence.as_deref().map(Path::new),
                snapshot.proof_baseline(),
                &driver_bindings(&snapshot)?,
            )?;
            let mut report = serde_json::to_value(freshness(&current, &previous.bindings))
                .map_err(|error| error.to_string())?;
            report["reusableAccepted"] = serde_json::to_value(previous.reusable(&current))
                .map_err(|error| error.to_string())?;
            report["productionSourceCensus"] = snapshot.production_census_report()?;
            serde_json::to_string(&report).map_err(|error| error.to_string())
        })();
        return match result {
            Ok(message) => {
                println!("{message}");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        };
    }
    if mode == "proof-review-object-bindings" {
        let (Some(digest), None) = (args.next(), args.next()) else {
            eprintln!("expected trusted review baseline path and digest");
            return ExitCode::from(2);
        };
        let result = (|| {
            use proof_spec_guard::review_binding::{decode_review, object_bindings};
            let bytes = fs::read(&repository).map_err(|error| error.to_string())?;
            let baseline =
                decode_review(&bytes, digest.to_str().ok_or("invalid baseline digest")?)?;
            serde_json::to_string(&object_bindings(&baseline)?).map_err(|error| error.to_string())
        })();
        return match result {
            Ok(message) => {
                println!("{message}");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        };
    }
    if matches!(
        mode.to_str(),
        Some("proof-review-baseline" | "proof-review-check" | "proof-review-census")
    ) {
        let Some(registry) = args.next() else {
            eprintln!("expected formal driver registry path");
            return ExitCode::from(2);
        };
        let result = (|| {
            use proof_spec_guard::review_binding::{
                compare_review, decode_review, snapshot_review,
            };
            let registry = fs::read(registry).map_err(|error| error.to_string())?;
            let candidate = snapshot_review(Path::new(&repository), &registry)?;
            if mode == "proof-review-baseline" || mode == "proof-review-census" {
                if args.next().is_some() {
                    return Err("unexpected proof review snapshot argument".into());
                }
                return if mode == "proof-review-census" {
                    serde_json::to_string(&candidate.production_census_report()?)
                        .map_err(|error| error.to_string())
                } else {
                    serde_json::to_string(&candidate).map_err(|error| error.to_string())
                };
            }
            let (Some(baseline), Some(digest), None) = (args.next(), args.next(), args.next())
            else {
                return Err(
                    "expected trusted proof review baseline and independently supplied digest"
                        .into(),
                );
            };
            let trusted = decode_review(
                &fs::read(baseline).map_err(|error| error.to_string())?,
                digest.to_str().ok_or("invalid baseline digest")?,
            )?;
            compare_review(&trusted, &candidate)?;
            Ok("Verus proof, registered producers and repository Rust source inventory unchanged; semantic coverage not established".into())
        })();
        return match result {
            Ok(message) => {
                println!("{message}");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        };
    }
    if mode == "proof-spec-check" {
        let (Some(trusted_baseline), Some(expected_digest), None) =
            (args.next(), args.next(), args.next())
        else {
            eprintln!(
                "usage: cockpit-projection-boundary proof-spec-check REPOSITORY TRUSTED_BASELINE EXPECTED_SHA256"
            );
            return ExitCode::from(2);
        };
        let result = fs::read(&trusted_baseline)
            .map_err(|error| error.to_string())
            .and_then(|data| {
                let expected = expected_digest
                    .to_str()
                    .ok_or("baseline digest must be UTF-8")?;
                proof_spec_guard::decode_trusted_baseline(&data, expected)
            })
            .and_then(|trusted| {
                let candidate = proof_spec_guard::snapshot(Path::new(&repository))?;
                proof_spec_guard::compare_baseline(&trusted, &candidate)
            });
        return match result {
            Ok(()) => {
                println!("Verus proof baseline unchanged");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        };
    }
    if args.next().is_some() {
        eprintln!("unexpected projection boundary argument");
        return ExitCode::from(2);
    }
    if mode == "reviewed-macro-drift" {
        return match module_direction::reviewed_macro_drift(Path::new(&repository)) {
            Ok(value) => {
                println!("{value}");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        };
    }
    if mode == "proof-inventory" {
        return match proof_spec_guard::inventory(Path::new(&repository)) {
            Ok(result) => {
                println!(
                    "{}",
                    serde_json::to_string(&result).expect("serialize proof inventory")
                );
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        };
    }
    if mode == "proof-baseline" {
        return match proof_spec_guard::snapshot(Path::new(&repository)) {
            Ok(result) => {
                println!(
                    "{}",
                    serde_json::to_string(&result).expect("serialize proof baseline")
                );
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        };
    }
    if mode == "dependencies" {
        return match dependency_direction::validate(Path::new(&repository))
            .and_then(|()| module_direction::validate(Path::new(&repository)))
        {
            Ok(()) => {
                println!("dependency direction boundary passed");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("dependency direction boundary regression: {error}");
                ExitCode::FAILURE
            }
        };
    }
    if mode == "ssot-sync-workflows" {
        return match workflow_projection::synchronize(Path::new(&repository)) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        };
    }
    if mode == "ssot-inventory" {
        return match configuration_ssot::snapshot(Path::new(&repository)) {
            Ok(entries) => {
                println!(
                    "{}",
                    serde_json::to_string(&entries).expect("serialize configuration inventory")
                );
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        };
    }
    if mode == "ssot" {
        return match ssot::validate(Path::new(&repository))
            .and_then(|()| configuration_ssot::validate(Path::new(&repository)))
            .and_then(|()| workflow_projection::apply(Path::new(&repository), false))
        {
            Ok(()) => {
                println!("source ownership and archive impact boundaries passed");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("source ownership or archive impact boundary regression: {error}");
                ExitCode::FAILURE
            }
        };
    }
    let Some(boundary) = mode.to_str().and_then(Boundary::parse) else {
        eprintln!("projection boundary must be dependencies, inspect, knowledge, or ssot");
        return ExitCode::from(2);
    };
    match validate(Path::new(&repository), boundary) {
        Ok(()) => {
            println!("{} projection boundary passed", boundary.name());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!(
                "{} projection boundary regression: {error}",
                boundary.name()
            );
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROJECTION: &str = "fn implementation_approach_internal( if persist {";
    const READ_ONLY: &str = "implementation_approach_read_only(&repo, &id)";
    const PERSISTING: &str = "implementation_approach(&repo, &id)";

    #[test]
    fn rejects_inspect_branch_persistence_missing_boundary_and_moved_read_only_call() {
        let good = format!("WorkItemCommand::Inspect {READ_ONLY} WorkItemCommand::Declare");
        assert!(inspect_source(&good, PROJECTION).is_ok());
        let both =
            format!("WorkItemCommand::Inspect {READ_ONLY} {PERSISTING} WorkItemCommand::Declare");
        assert_eq!(
            inspect_source(&both, PROJECTION).unwrap_err(),
            "inspect still calls the persisting approach API"
        );
        let moved = format!("WorkItemCommand::Inspect WorkItemCommand::Declare {READ_ONLY}");
        assert!(inspect_source(&moved, PROJECTION).is_err());
        let missing_end = format!("WorkItemCommand::Inspect {READ_ONLY}");
        assert!(inspect_source(&missing_end, PROJECTION).is_err());
        assert!(inspect_source(&good, "fn implementation_approach_internal(").is_err());
    }

    #[test]
    fn rejects_missing_localized_commands_and_write_free_overclaims() {
        assert!(inspect_docs("`work-item inspect`", "work-item inspect --repo .").is_ok());
        assert!(inspect_docs("", "work-item inspect --repo .").is_err());
        assert!(inspect_docs("`work-item inspect`", "work-item inspect").is_err());
        let reference = "repository-local-derived";
        let commands = "knowledge query uses a repository-local projection";
        assert!(knowledge_docs(reference, commands).is_ok());
        for claim in WRITE_FREE_CLAIMS {
            assert!(knowledge_docs(&format!("{reference} {claim}"), commands).is_err());
        }
        assert!(knowledge_docs("", commands).is_err());
        for term in ["knowledge query", "repository-local", "projection"] {
            assert!(knowledge_docs(reference, &commands.replace(term, "")).is_err());
        }
    }
}
