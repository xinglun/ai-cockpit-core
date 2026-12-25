use serde::{Deserialize, Serialize};
use std::env;
use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::io::{self, Write};
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const LIMIT: Duration = Duration::from_secs(900);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Report {
    schema_version: u8,
    coverage: &'static str,
    complete: bool,
    head_revision: String,
    passed: bool,
    command: Option<Vec<String>>,
    selected_check: String,
    selected_package: Option<String>,
    omitted_scope: [&'static str; 4],
    #[serde(skip_serializing_if = "Option::is_none")]
    diagnostic: Option<String>,
    exit_code: i32,
}

#[derive(Deserialize)]
struct Metadata {
    packages: Vec<Package>,
    workspace_members: Vec<String>,
}

#[derive(Deserialize)]
struct Package {
    name: String,
    id: String,
}

fn exit_code(status: ExitStatus) -> i32 {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return -signal;
        }
    }
    status.code().unwrap_or(1)
}

fn checked_output(program: &str, args: &[&str]) -> Result<Vec<u8>> {
    let output = Command::new(program)
        .args(args)
        .stderr(Stdio::inherit())
        .output()?;
    if !output.status.success() {
        let argv = std::iter::once(program)
            .chain(args.iter().copied())
            .map(|s| format!("'{s}'"))
            .collect::<Vec<_>>()
            .join(", ");
        return Err(format!(
            "Command '[{argv}]' returned non-zero exit status {}.",
            exit_code(output.status)
        )
        .into());
    }
    Ok(output.stdout)
}

fn select(report: &Report, package: &str) -> Result<Vec<String>> {
    match report.selected_check.as_str() {
        "prechecks" => Ok(vec![
            "cargo".into(),
            "run".into(),
            "--locked".into(),
            "--offline".into(),
            "--quiet".into(),
            "--manifest-path".into(),
            "tests/ci/repository-prechecks/Cargo.toml".into(),
            "--".into(),
            "--repo".into(),
            env::current_dir()?
                .to_str()
                .ok_or("repository path is not UTF-8")?
                .into(),
        ]),
        "package-tests" => {
            if !package
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphanumeric)
                || !package
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
            {
                return Err("select one literal workspace package name".into());
            }
            let metadata: Metadata = serde_json::from_slice(&checked_output(
                "cargo",
                &["metadata", "--locked", "--no-deps", "--format-version", "1"],
            )?)?;
            if !metadata
                .packages
                .iter()
                .any(|p| p.name == package && metadata.workspace_members.contains(&p.id))
            {
                return Err("package is not a current workspace member".into());
            }
            Ok(["cargo", "test", "--locked", "--package", package]
                .map(String::from)
                .into())
        }
        _ => Err("unsupported development check".into()),
    }
}

#[cfg(target_os = "macos")]
fn darwin_tempdir() -> Result<std::path::PathBuf> {
    use std::path::PathBuf;
    let dirs = ["TMPDIR", "TEMP", "TMP"]
        .into_iter()
        .filter_map(env::var_os)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .chain(["/tmp", "/var/tmp", "/usr/tmp"].map(PathBuf::from))
        .chain(env::current_dir().ok());
    for dir in dirs {
        if let Ok(path) = dir.canonicalize() {
            let probe = path.join(format!(".cockpit-development-temp-{}", std::process::id()));
            if let Ok(file) = fs::File::create_new(&probe) {
                drop(file);
                fs::remove_file(probe)?;
                return Ok(path);
            }
        }
    }
    Err("no usable temporary directory".into())
}

fn execute(argv: &[String], limit: Duration) -> Result<i32> {
    let mut command = Command::new(&argv[0]);
    command.args(&argv[1..]);
    #[cfg(target_os = "macos")]
    command.env("TMPDIR", darwin_tempdir()?);
    let mut child = command.spawn()?;
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(exit_code(status));
        }
        let remaining = limit.saturating_sub(start.elapsed());
        if remaining.is_zero() {
            if let Err(error) = child.kill()
                && child.try_wait()?.is_none()
            {
                return Err(error.into());
            }
            child.wait()?;
            let args = argv
                .iter()
                .map(|s| format!("'{s}'"))
                .collect::<Vec<_>>()
                .join(", ");
            return Err(format!(
                "Command '[{args}]' timed out after {} seconds",
                limit.as_secs_f64()
            )
            .into());
        }
        std::thread::sleep(remaining.min(Duration::from_millis(25)));
    }
}

struct SpacedJson;

impl serde_json::ser::Formatter for SpacedJson {
    fn begin_array_value<W: Write + ?Sized>(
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

    fn begin_object_key<W: Write + ?Sized>(
        &mut self,
        writer: &mut W,
        first: bool,
    ) -> io::Result<()> {
        self.begin_array_value(writer, first)
    }

    fn begin_object_value<W: Write + ?Sized>(&mut self, writer: &mut W) -> io::Result<()> {
        writer.write_all(b": ")
    }
}

fn json_line(text: &str) -> Result<String> {
    let mut out = String::with_capacity(text.len() + 1);
    for c in text.chars() {
        if c >= '\u{7f}' {
            for unit in c.encode_utf16(&mut [0; 2]) {
                write!(out, "\\u{unit:04x}")?;
            }
        } else {
            out.push(c);
        }
    }
    out.push('\n');
    if cfg!(windows) {
        out = out.replace('\n', "\r\n");
    }
    Ok(out)
}

fn run() -> Result<i32> {
    let head = String::from_utf8(checked_output("git", &["rev-parse", "HEAD"])?)?;
    let selected_check = env::var("DEVELOPMENT_CHECK")?;
    let selected_package = if selected_check == "package-tests" {
        Some(env::var("DEVELOPMENT_PACKAGE")?)
    } else {
        None
    };
    let mut report = Report {
        schema_version: 1,
        coverage: "development_partial",
        complete: false,
        head_revision: head.trim().to_owned(),
        passed: false,
        command: None,
        selected_check,
        selected_package,
        omitted_scope: [
            "other workspace checks",
            "other platforms",
            "full quality route",
            "release validation",
        ],
        diagnostic: None,
        exit_code: 1,
    };
    let result = (|| {
        let expected = env::var("EXPECTED_SHA")?;
        if report.head_revision != expected {
            return Err("checkout does not match selected workflow SHA".into());
        }
        let package = env::var("DEVELOPMENT_PACKAGE")?;
        let argv = select(&report, &package)?;
        execute(report.command.insert(argv), LIMIT)
    })();
    match result {
        Ok(code) => {
            report.exit_code = code;
            report.passed = code == 0;
        }
        Err(error) => report.diagnostic = Some(error.to_string()),
    }
    let path = env::var_os("RESULT_PATH").ok_or("missing RESULT_PATH")?;
    fs::write(path, json_line(&serde_json::to_string_pretty(&report)?)?)?;
    let mut bytes = Vec::new();
    report.serialize(&mut serde_json::Serializer::with_formatter(
        &mut bytes, SpacedJson,
    ))?;
    io::stdout()
        .lock()
        .write_all(json_line(std::str::from_utf8(&bytes)?)?.as_bytes())?;
    Ok(report.exit_code)
}

fn verify_workflow_source() -> Result<()> {
    let workflow_source =
        env::var_os("DEVELOPMENT_WORKFLOW_SOURCE").ok_or("missing DEVELOPMENT_WORKFLOW_SOURCE")?;
    let expected = env::var("GITHUB_WORKFLOW_SHA")?;
    let source = std::path::PathBuf::from(workflow_source).canonicalize()?;
    if source == env::current_dir()?.canonicalize()? {
        return Err("workflow source must be separate from the selected checkout".into());
    }
    let output = Command::new("git")
        .args(["rev-parse", "--verify", "HEAD"])
        .current_dir(source)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_COMMON_DIR")
        .output()?;
    if !output.status.success() || std::str::from_utf8(&output.stdout)?.trim() != expected {
        return Err("workflow source checkout does not match GITHUB_WORKFLOW_SHA".into());
    }
    Ok(())
}

fn run_entrypoint() -> Result<i32> {
    match env::args_os().skip(1).collect::<Vec<_>>().as_slice() {
        [] => {}
        [mode] if mode == "--verify-workflow-source" => verify_workflow_source()?,
        _ => return Err("usage: cockpit-development-check [--verify-workflow-source]".into()),
    }
    run()
}

fn main() {
    match run_entrypoint() {
        Ok(code) => std::process::exit(code),
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(unix)]
    fn ordinary_child_exits_and_timeout_reaps_it() {
        const EXIT_FIXTURE_ARGS: [&str; 4] = [
            "--exact",
            "tests::ordinary_child_exits_and_timeout_reaps_it",
            "--skip",
            "__cockpit_development_check_child_exit_17",
        ];
        if env::args_os().skip(1).eq(EXIT_FIXTURE_ARGS) {
            std::process::exit(17);
        }
        let executable = env::current_exe()
            .unwrap()
            .into_os_string()
            .into_string()
            .unwrap();
        let exit_fixture: Vec<_> = std::iter::once(executable)
            .chain(EXIT_FIXTURE_ARGS.map(String::from))
            .collect();
        assert_eq!(execute(&exit_fixture, LIMIT).unwrap(), 17);
        let error = execute(&["sleep".into(), "30".into()], Duration::from_millis(40)).unwrap_err();
        assert!(error.to_string().contains("timed out"));
        assert_eq!(LIMIT.as_secs(), 900);
    }
}
