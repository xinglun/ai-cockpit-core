use chrono::{SecondsFormat, Utc};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    env,
    ffi::{OsStr, OsString},
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Command, ExitCode, ExitStatus, Output, Stdio},
};

const USAGE: &str = "usage: cockpit-final-replacement-acceptance --source <checkout> --repo <repository> [--output <directory>] [--runtime <binary>]";
const SOURCE_EMPTY: &str = "not-configured";

struct Options {
    source: PathBuf,
    repo: PathBuf,
    output: Option<PathBuf>,
    runtime: OsString,
}

enum ArgumentError {
    Usage,
    MissingValue(String),
}

fn options() -> Result<Options, ArgumentError> {
    let mut source = None;
    let mut repo = None;
    let mut output = None;
    let mut runtime = env::var_os("AI_COCKPIT_BIN")
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "ai-cockpit".into());
    let mut args = env::args_os().skip(1);
    while let Some(option) = args.next() {
        let target = match option.to_str() {
            Some("--source") => &mut source,
            Some("--repo") => &mut repo,
            Some("--output") => &mut output,
            Some("--runtime") => {
                runtime = argument_value(&mut args, "--runtime")?;
                continue;
            }
            _ => return Err(ArgumentError::Usage),
        };
        *target = Some(argument_value(&mut args, &option.to_string_lossy())?);
    }
    Ok(Options {
        source: source.ok_or(ArgumentError::Usage)?.into(),
        repo: repo.ok_or(ArgumentError::Usage)?.into(),
        output: output.map(Into::into),
        runtime,
    })
}

fn argument_value(
    args: &mut impl Iterator<Item = OsString>,
    option: &str,
) -> Result<OsString, ArgumentError> {
    args.next()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| ArgumentError::MissingValue(option.to_owned()))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RuntimeIdentity {
    runtime_version: String,
    runtime_digest: String,
    repository_id: String,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
enum ResultState {
    Passed,
    Failed,
}

#[derive(Serialize)]
struct Step {
    name: &'static str,
    status: ResultState,
    reason: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Acceptance {
    schema_version: u8,
    acceptance: &'static str,
    state: ResultState,
    recorded_at: String,
    #[serde(flatten)]
    identity: RuntimeIdentity,
    reference_source_state: &'static str,
    steps: Vec<Step>,
}

#[cfg(unix)]
fn executable(path: &Path) -> bool {
    path.is_file() && rustix::fs::access(path, rustix::fs::Access::EXEC_OK).is_ok()
}

#[cfg(not(unix))]
fn executable(path: &Path) -> bool {
    path.is_file()
}

fn installed_runtime(name: &OsStr) -> Option<PathBuf> {
    let selected = Path::new(name);
    if selected.is_absolute() || selected.components().count() > 1 {
        return executable(selected).then(|| selected.to_path_buf());
    }
    let path = env::var_os("PATH").unwrap_or_default();
    env::split_paths(&path)
        .map(|directory| directory.join(selected))
        .flat_map(|candidate| {
            let mut with_suffix = candidate.as_os_str().to_os_string();
            with_suffix.push(env::consts::EXE_SUFFIX);
            [candidate, PathBuf::from(with_suffix)]
        })
        .find(|candidate| executable(candidate))
}

fn sha256(path: &Path) -> io::Result<String> {
    let mut hash = Sha256::new();
    io::copy(&mut File::open(path)?, &mut hash)?;
    Ok(format!("{:x}", hash.finalize()))
}

struct HarnessError {
    code: u8,
    diagnostic: String,
}

impl From<String> for HarnessError {
    fn from(diagnostic: String) -> Self {
        Self {
            code: 1,
            diagnostic,
        }
    }
}

fn failed_runtime_status(operation: &str, status: ExitStatus) -> HarnessError {
    #[cfg(unix)]
    let code = {
        use std::os::unix::process::ExitStatusExt;
        status
            .code()
            .or_else(|| status.signal().map(|signal| 128 + signal))
    };
    #[cfg(not(unix))]
    let code = status.code();
    HarnessError {
        code: code.and_then(|value| u8::try_from(value).ok()).unwrap_or(1),
        diagnostic: format!("installed runtime {operation} exited with {status}"),
    }
}

fn runtime_output(command: &mut Command) -> Result<Output, HarnessError> {
    let program = format!("{:?}", command.get_program());
    let output = command
        .output()
        .map_err(|error| format!("{program}: {error}"))?;
    io::stderr()
        .write_all(&output.stderr)
        .map_err(|error| error.to_string())?;
    Ok(output)
}

fn runtime_identity(runtime: &Path, repo: &Path) -> Result<RuntimeIdentity, HarnessError> {
    let version = runtime_output(Command::new(runtime).arg("--version"))?;
    if !version.status.success() {
        return Err(failed_runtime_status("--version", version.status));
    }
    let version = std::str::from_utf8(&version.stdout).map_err(|error| error.to_string())?;
    let version = version.trim_end_matches('\n');
    let runtime_version = version
        .strip_prefix("ai-cockpit ")
        .unwrap_or(version)
        .to_owned();
    let runtime_digest = format!(
        "sha256:{}",
        sha256(runtime).map_err(|error| error.to_string())?
    );
    let status_output = runtime_output(Command::new(runtime).args(["status", "--repo"]).arg(repo))?;
    let status: Value = serde_json::from_slice(&status_output.stdout)
        .map_err(|error| format!("runtime status is not JSON: {error}"))?;
    let repository_id = status["repositoryId"]
        .as_str()
        .ok_or_else(|| "runtime status is missing repositoryId".to_owned())?
        .to_owned();
    if !status_output.status.success() {
        return Err(failed_runtime_status("status", status_output.status));
    }
    Ok(RuntimeIdentity {
        runtime_version,
        runtime_digest,
        repository_id,
    })
}

fn create_output(path: &Path) -> io::Result<PathBuf> {
    fs::create_dir_all(path)?;
    let output = path.canonicalize()?;
    for entry in fs::read_dir(&output)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name == "SHA256SUMS"
            || (!name.starts_with('.') && (name.ends_with(".json") || name.ends_with(".txt")))
        {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(output)
}

fn last_diagnostic(path: &Path) -> io::Result<Option<String>> {
    let mut output = String::new();
    File::open(path)?.read_to_string(&mut output)?;
    Ok(output
        .split_terminator('\n')
        .next_back()
        .map(|line| line.trim_end_matches('\r').replace('\t', " "))
        .filter(|line| !line.is_empty()))
}

fn run_step(name: &'static str, command: &mut Command, output: &Path) -> io::Result<Step> {
    let log = output.join(format!("{name}.log"));
    let mut file = File::create(&log)?;
    let launched = command
        .stdout(Stdio::from(file.try_clone()?))
        .stderr(Stdio::from(file.try_clone()?))
        .status();
    let passed = match launched {
        Ok(status) => status.success(),
        Err(error) => {
            writeln!(file, "{:?}: {error}", command.get_program())?;
            false
        }
    };
    Ok(Step {
        name,
        status: if passed {
            ResultState::Passed
        } else {
            ResultState::Failed
        },
        reason: if passed { None } else { last_diagnostic(&log)? },
    })
}

fn cargo_test(source: &Path, package: &str, test: &str) -> Command {
    let mut command = Command::new("cargo");
    command.current_dir(source).args([
        "test",
        "-p",
        package,
        "--test",
        test,
        "--",
        "--test-threads=1",
    ]);
    command
}

fn acceptance_steps(source: &Path, runtime: &Path, output: &Path) -> io::Result<Vec<Step>> {
    let mut performance = Command::new("cargo");
    performance
        .current_dir(source)
        .args(["test", "--locked", "--manifest-path"])
        .arg(source.join("Cargo.toml"))
        .args([
            "-p",
            "cockpit-verification",
            "--test",
            "performance_regression_gate",
            "--",
            "--test-threads=1",
        ]);
    let mut workflow = Command::new("cargo");
    workflow
        .current_dir(source)
        .args([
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
        ])
        .arg(source.join(".github/workflows/release.yml"));
    let mut reference = Command::new(runtime);
    reference
        .current_dir(source)
        .arg("__reference-source-policy-regression");
    let mut steps = [
        (
            "conformance-corpus",
            cargo_test(source, "cockpit-core", "conformance"),
        ),
        (
            "adversarial-corpus",
            cargo_test(source, "cockpit-core", "adversarial_v2"),
        ),
        ("performance-regression", performance),
        ("release-workflow-policy", workflow),
        (
            "outcome-dialog-test",
            cargo_test(source, "cockpit-cli", "intelligence"),
        ),
        ("reference-source-policy", reference),
    ]
    .into_iter()
    .map(|(name, mut command)| run_step(name, &mut command, output))
    .collect::<io::Result<Vec<_>>>()?;
    steps.push(check_no_copied_runtime(source, output)?);
    Ok(steps)
}

fn check_no_copied_runtime(source: &Path, output: &Path) -> io::Result<Step> {
    let listed = Command::new("git")
        .arg("-C")
        .arg(source)
        .arg("ls-files")
        .output()?;
    let name = "no-copied-v1-runtime";
    if !listed.status.success() {
        return Ok(Step {
            name,
            status: ResultState::Failed,
            reason: Some("unable to list tracked source paths".into()),
        });
    }
    let prefixes = ["Makefile.ai", "ai_cockpit/", "installer/", "runtime/"];
    let tracked = String::from_utf8_lossy(&listed.stdout);
    let copied = tracked
        .lines()
        .filter(|path| {
            prefixes
                .iter()
                .any(|prefix| path.starts_with(prefix) || path.contains(&format!("/{prefix}")))
        })
        .collect::<Vec<_>>();
    if copied.is_empty() {
        return Ok(Step {
            name,
            status: ResultState::Passed,
            reason: None,
        });
    }
    fs::write(
        output.join("copied-v1-runtime.txt"),
        format!("{}\n", copied.join("\n")),
    )?;
    Ok(Step {
        name,
        status: ResultState::Failed,
        reason: Some("tracked V1 runtime paths detected".into()),
    })
}

fn checksum_files(directory: &Path, root: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let path = entry.path();
        let kind = entry.file_type()?;
        if kind.is_dir() {
            checksum_files(&path, root, files)?;
        } else if kind.is_file() && entry.file_name() != "SHA256SUMS" {
            let relative = path.strip_prefix(root).map_err(io::Error::other)?;
            files.push(relative.to_path_buf());
        }
    }
    Ok(())
}

fn write_checksums(output: &Path) -> io::Result<()> {
    let mut files = Vec::new();
    checksum_files(output, output, &mut files)?;
    files.sort_by(|left, right| left.as_os_str().cmp(right.as_os_str()));
    let mut sums = File::create(output.join("SHA256SUMS"))?;
    for relative in files {
        writeln!(
            sums,
            "{}  {}",
            sha256(&output.join(&relative))?,
            relative
                .to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, "/")
        )?;
    }
    Ok(())
}

fn write_payload(path: &Path, report: &Acceptance) -> io::Result<()> {
    use std::fmt::Write as _;
    let json = serde_json::to_string_pretty(report).map_err(io::Error::other)?;
    let mut escaped = String::with_capacity(json.len());
    for character in json.chars() {
        if character >= '\u{7f}' {
            for unit in character.encode_utf16(&mut [0; 2]) {
                write!(escaped, "\\u{unit:04x}").map_err(io::Error::other)?;
            }
        } else {
            escaped.push(character);
        }
    }
    escaped.push('\n');
    fs::write(path, escaped)
}

fn run(args: Options) -> Result<(ResultState, PathBuf), HarnessError> {
    let source = args
        .source
        .canonicalize()
        .map_err(|error| format!("source checkout: {error}"))?;
    let repo = args
        .repo
        .canonicalize()
        .map_err(|error| format!("repository checkout: {error}"))?;
    if !repo.join(".git").is_dir() && !repo.join(".git").is_file() {
        return Err(format!("repository is not a Git checkout: {}", repo.display()).into());
    }
    let runtime = installed_runtime(&args.runtime).ok_or_else(|| {
        format!(
            "installed runtime not found: {}",
            args.runtime.to_string_lossy()
        )
    })?;
    let output = create_output(
        &args
            .output
            .unwrap_or_else(|| source.join("target/final-replacement-acceptance")),
    )
    .map_err(|error| format!("acceptance output: {error}"))?;
    let identity = runtime_identity(&runtime, &repo)?;
    let runtime_path = if runtime.is_absolute() {
        runtime.clone()
    } else {
        std::path::absolute(&runtime).map_err(|error| error.to_string())?
    };
    fs::write(output.join("runtime.txt"), format!(
        "runtime={}\nversion={}\ndigest={}\nrepositoryId={}\nreferenceSourceState={SOURCE_EMPTY}\n",
        runtime.display(), identity.runtime_version, identity.runtime_digest, identity.repository_id
    )).map_err(|error| error.to_string())?;
    let steps =
        acceptance_steps(&source, &runtime_path, &output).map_err(|error| error.to_string())?;
    let state = if steps
        .iter()
        .any(|step| matches!(step.status, ResultState::Failed))
    {
        ResultState::Failed
    } else {
        ResultState::Passed
    };
    let report = Acceptance {
        schema_version: 1,
        acceptance: "final_replacement",
        state,
        recorded_at: Utc::now().to_rfc3339_opts(SecondsFormat::Micros, true),
        identity,
        reference_source_state: SOURCE_EMPTY,
        steps,
    };
    write_payload(&output.join("acceptance.json"), &report).map_err(|error| error.to_string())?;
    write_checksums(&output).map_err(|error| error.to_string())?;
    Ok((state, output))
}

fn main() -> ExitCode {
    let args = match options() {
        Ok(value) => value,
        Err(ArgumentError::Usage) => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
        Err(ArgumentError::MissingValue(option)) => {
            eprintln!("missing {option} value");
            return ExitCode::FAILURE;
        }
    };
    match run(args) {
        Ok((ResultState::Passed, output)) => {
            println!("final replacement acceptance passed: {}", output.display());
            ExitCode::SUCCESS
        }
        Ok((ResultState::Failed, output)) => {
            eprintln!(
                "final replacement acceptance failed; see {}",
                output.join("acceptance.json").display()
            );
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("{}", error.diagnostic);
            ExitCode::from(error.code)
        }
    }
}
