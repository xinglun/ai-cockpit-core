use cockpit_verification::gate_plan::GateDefinition;
use serde::Serialize;
use serde_json::{Value, json, ser::Formatter};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;

const INPUTS: [&str; 2] = [
    "tests/conformance/reference-source.lock",
    "tests/conformance/v1-reference.lock",
];
const UNCONFIGURED: &str = "optional_historical_corpus_not_configured";
pub(crate) const COMMAND: &str = "__reference-inventory";

#[derive(Clone, Copy)]
pub(crate) enum Mode {
    Optional,
    Required,
}

impl Mode {
    fn parse(mode: &str) -> Option<Self> {
        match mode {
            "optional" => Some(Self::Optional),
            "required" => Some(Self::Required),
            _ => None,
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Optional => "optional",
            Self::Required => "required",
        }
    }
}

pub(crate) fn canonical_optional(gate: &GateDefinition) -> bool {
    let command = [
        "cargo",
        "run",
        "--locked",
        "--offline",
        "--quiet",
        "-p",
        "cockpit-cli",
        "--bin",
        "ai-cockpit",
        "--",
        COMMAND,
        "optional",
    ];
    gate.id == "conformance_reference_file_inventory"
        && gate.command.iter().map(String::as_str).eq(command)
}

pub(crate) fn run(arguments: impl Iterator<Item = std::ffi::OsString>) -> i32 {
    let args = arguments.collect::<Vec<_>>();
    let (mode, root) = match args.as_slice() {
        [mode] => (mode, Path::new(".")),
        [mode, option, root] if option == "--repo" => (mode, Path::new(root)),
        _ => return 2,
    };
    let Some(mode) = mode.to_str().and_then(Mode::parse) else {
        return 2;
    };
    let root = if root.as_os_str().is_empty() {
        Path::new(".")
    } else {
        root
    };
    if let Err(error) = fs::metadata(root) {
        eprintln!("reference inventory repository {}: {error}", root.display());
        return 1;
    }
    match availability(root, mode) {
        None => {
            eprintln!(
                "BLOCKED: the historical external-reference inventory was intentionally omitted from this clean source copy."
            );
            eprintln!(
                "No source-comparison coverage is asserted. Configure and review a permitted, non-company reference corpus before re-enabling this gate."
            );
            1
        }
        Some(report) => {
            let stdout = io::stdout().lock();
            let mut stdout = stdout;
            let mut serializer =
                serde_json::Serializer::with_formatter(&mut stdout, LegacyJsonSpacing);
            if let Err(error) = report
                .serialize(&mut serializer)
                .map_err(io::Error::other)
                .and_then(|()| writeln!(stdout))
            {
                eprintln!("{error}");
                return 1;
            }
            if report["state"] == "unavailable" {
                3
            } else {
                1
            }
        }
    }
}

pub(crate) fn accept_unavailable(
    repository: &Path,
    gate: &GateDefinition,
    exit_code: i32,
    stdout: &str,
    stderr: &str,
) -> Option<Value> {
    if !canonical_optional(gate)
        || exit_code != 3
        || !stderr.trim().is_empty()
        || fs::metadata(repository).is_err()
    {
        return None;
    }
    let report = availability(repository, Mode::Optional)?;
    let actual: Value = crate::historical_gate_receipt::parse(stdout).ok()?;
    (report["state"] == "unavailable" && actual == report).then(|| {
        json!({
            "state": "not_applicable",
            "notApplicableReason": UNCONFIGURED,
            "coverageClaimed": false,
            "historicalEvaluation": report,
        })
    })
}

fn availability(root: &Path, mode: Mode) -> Option<Value> {
    let mut report = json!({
        "schemaVersion": 1,
        "mode": mode.name(),
        "evaluation": "reference-inventory",
        "coverageClaimed": false,
    });
    let mut missing = Vec::new();
    for relative in INPUTS {
        match readable_input(root, relative) {
            Ok(true) => {}
            Ok(false) => missing.push(relative),
            Err(detail) => {
                report["state"] = json!("failed");
                report["reason"] = json!("historical_corpus_unreadable");
                report["detail"] = json!(detail);
                return Some(report);
            }
        }
    }
    if missing.is_empty() {
        return None;
    }
    let unavailable = matches!(mode, Mode::Optional) && missing.len() == INPUTS.len();
    report["state"] = json!(if unavailable { "unavailable" } else { "failed" });
    report["reason"] = json!(if unavailable {
        UNCONFIGURED
    } else {
        "historical_corpus_required_or_incomplete"
    });
    report["missingInputs"] = json!(missing);
    Some(report)
}

pub(crate) fn readable_input(root: &Path, relative: &str) -> Result<bool, String> {
    let mut path = root.to_path_buf();
    let mut parts = relative.split('/').peekable();
    while let Some(part) = parts.next() {
        path.push(part);
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(format!("{}: {error}", path.display())),
        };
        if parts.peek().is_some() {
            if !metadata.is_dir() {
                return Err(format!("unsafe corpus parent: {relative}"));
            }
        } else if !metadata.is_file() {
            return Err(format!("unsafe corpus file: {relative}"));
        }
    }
    File::open(&path)
        .and_then(|mut file| file.read(&mut [0]))
        .map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(true)
}

pub(crate) struct LegacyJsonSpacing;

impl Formatter for LegacyJsonSpacing {
    fn begin_array_value<W: ?Sized + Write>(
        &mut self,
        writer: &mut W,
        first: bool,
    ) -> io::Result<()> {
        if first {
            Ok(())
        } else {
            writer.write_all(b", ")
        }
    }

    fn begin_object_key<W: ?Sized + Write>(
        &mut self,
        writer: &mut W,
        first: bool,
    ) -> io::Result<()> {
        self.begin_array_value(writer, first)
    }

    fn begin_object_value<W: ?Sized + Write>(&mut self, writer: &mut W) -> io::Result<()> {
        writer.write_all(b": ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn historical_gate_applicability_requires_bound_command_receipt_and_absence() {
        let root = tempfile::tempdir().expect("isolated repository");
        let command = [
            "cargo",
            "run",
            "--locked",
            "--offline",
            "--quiet",
            "-p",
            "cockpit-cli",
            "--bin",
            "ai-cockpit",
            "--",
            COMMAND,
            "optional",
        ];
        let gate = json!({
            "id": "conformance_reference_file_inventory",
            "category": "conformance",
            "minimumProfile": "standard",
            "command": command,
        });
        let check = |gate: Value, exit_code, stdout: &str, stderr: &str| {
            let gate = serde_json::from_value(gate).expect("test gate JSON");
            accept_unavailable(root.path(), &gate, exit_code, stdout, stderr)
        };
        let report = availability(root.path(), Mode::Optional).expect("inventory report");
        let stdout = report.to_string();
        let accepted = check(gate.clone(), 3, &stdout, "").expect("known optional absence");
        assert_eq!(accepted["state"], "not_applicable");
        assert_eq!(accepted["coverageClaimed"], false);
        assert!(check(gate.clone(), 1, &stdout, "").is_none());
        assert!(check(gate.clone(), 3, &stdout, "diagnostic").is_none());
        assert!(check(gate.clone(), 3, r#"{"state":"unavailable"}"#, "").is_none());
        let mut changed_receipt = report.clone();
        changed_receipt["coverageClaimed"] = json!(true);
        assert!(check(gate.clone(), 3, &changed_receipt.to_string(), "").is_none());
        changed_receipt = report;
        changed_receipt["missingInputs"] = json!([INPUTS[0]]);
        assert!(check(gate.clone(), 3, &changed_receipt.to_string(), "").is_none());

        let mut altered = gate.clone();
        altered["command"][11] = json!("required");
        assert!(check(altered, 3, &stdout, "").is_none());
        let mut altered = gate.clone();
        altered["command"][0] = json!("./cargo");
        assert!(check(altered, 3, &stdout, "").is_none());

        fs::create_dir_all(root.path().join("tests/conformance")).expect("fixture directory");
        fs::create_dir(root.path().join(INPUTS[0])).expect("non-regular input");
        assert!(check(gate, 3, &stdout, "").is_none());
    }
}
