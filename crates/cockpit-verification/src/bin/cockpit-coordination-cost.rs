use serde::Serialize;
use std::{
    env,
    error::Error,
    ffi::OsString,
    fs, io,
    path::{Component, Path, PathBuf},
    process::{Command, ExitCode, ExitStatus, Stdio},
    time::Instant,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const USAGE: &str = "usage: cockpit-coordination-cost [-h] [--repo REPO] [--binary BINARY]";

#[derive(Default)]
struct Arguments {
    repo: Option<PathBuf>,
    binary: Option<PathBuf>,
}

fn parse(
    mut values: impl Iterator<Item = OsString>,
) -> std::result::Result<Option<Arguments>, String> {
    let mut args = Arguments::default();
    while let Some(argument) = values.next() {
        let text = argument.to_str().ok_or("invalid option")?;
        let (flag, inline) = text
            .split_once('=')
            .map_or((text, None), |(k, v)| (k, Some(v)));
        if (flag == "-h" || (flag.len() > 2 && "--help".starts_with(flag))) && inline.is_none() {
            return Ok(None);
        }
        let field = if flag.len() > 2 && "--repo".starts_with(flag) {
            &mut args.repo
        } else if flag.len() > 2 && "--binary".starts_with(flag) {
            &mut args.binary
        } else {
            return Err(format!("unrecognized argument: {text}"));
        };
        let value = match inline {
            Some(value) => OsString::from(value),
            None => values
                .next()
                .filter(|v| {
                    let text = v.to_string_lossy();
                    !text.starts_with('-') || text == "-" || text.parse::<f64>().is_ok()
                })
                .ok_or_else(|| format!("{flag} requires a value"))?,
        };
        *field = Some(argument_path(Path::new(&value)));
    }
    Ok(Some(args))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Sample<'a> {
    label: &'a str,
    state: &'static str,
    elapsed_ms: f64,
    command: Option<Vec<&'a Path>>,
    return_code: Option<i32>,
    coordination_file_count: usize,
    process_count: usize,
    temporary_disk_bytes: usize,
    unavailable_reason: Option<String>,
}

#[derive(Serialize)]
struct Comparison {
    state: &'static str,
    reason: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Report<'a> {
    schema_version: u8,
    repository: PathBuf,
    runtime: Option<&'a Path>,
    samples: Vec<Sample<'a>>,
    baseline_comparison: Comparison,
    benefit_claim: &'static str,
}

fn argument_path(path: &Path) -> PathBuf {
    let clean: PathBuf = path
        .components()
        .filter(|c| *c != Component::CurDir)
        .collect();
    if clean.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        clean
    }
}

fn repository_path(path: &Path) -> io::Result<PathBuf> {
    resolve_components(&std::path::absolute(path)?, &mut Vec::new())
}

fn resolve_components(path: &Path, links: &mut Vec<PathBuf>) -> io::Result<PathBuf> {
    let mut resolved = PathBuf::new();
    for component in path.components() {
        if component == Component::ParentDir {
            resolved.pop();
        } else {
            resolved.push(component);
            if let Ok(existing) = resolved.canonicalize() {
                resolved = existing;
            } else if let Ok(target) = resolved.read_link() {
                if links.contains(&resolved) {
                    return Err(io::Error::other("symbolic link loop in repository path"));
                }
                links.push(resolved.clone());
                resolved.pop();
                resolved = resolve_components(&resolved.join(target), links)?;
                links.pop();
            }
        }
    }
    Ok(resolved)
}

fn file_count(root: PathBuf) -> usize {
    let mut directories = vec![root];
    let mut count = 0;
    while let Some(directory) = directories.pop() {
        let Ok(entries) = fs::read_dir(directory) else {
            continue;
        };
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                directories.push(entry.path());
            } else if entry.path().is_file() {
                count += 1;
            }
        }
    }
    count
}

fn return_code(status: ExitStatus) -> i32 {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return -signal;
        }
    }
    status.code().unwrap_or(1)
}

fn sample<'a>(repo: &'a Path, label: &'a str, binary: Option<&'a Path>) -> Result<Sample<'a>> {
    let start = Instant::now();
    let (state, command, code, reason) = if let Some(runtime) = binary.filter(|p| p.is_file()) {
        let args = [
            Path::new("work-item"),
            Path::new("coordination"),
            Path::new("inspect"),
            Path::new("--repo"),
            repo,
        ];
        let output = Command::new(runtime)
            .args(args)
            .current_dir(repo)
            .stdin(Stdio::inherit())
            .output()?;
        std::str::from_utf8(&output.stdout)?;
        let stderr = std::str::from_utf8(&output.stderr)?.trim();
        let code = return_code(output.status);
        let reason = (code != 0).then(|| {
            if stderr.is_empty() {
                "inspect failed".to_string()
            } else {
                cockpit_verification::text_normalization::normalize_text_line_endings(stderr)
            }
        });
        let command = std::iter::once(runtime).chain(args).collect();
        (
            if code == 0 { "observed" } else { "failed" },
            Some(command),
            Some(code),
            reason,
        )
    } else {
        (
            "unavailable",
            None,
            None,
            Some("candidate Runtime binary was not supplied".into()),
        )
    };
    let elapsed_ms = start.elapsed().as_nanos() as f64 / 1_000_000.0;
    Ok(Sample {
        label,
        state,
        elapsed_ms,
        process_count: usize::from(command.is_some()),
        command,
        return_code: code,
        coordination_file_count: file_count(repo.join(".git/.ai-cockpit/coordination")),
        temporary_disk_bytes: 0,
        unavailable_reason: reason,
    })
}

fn report<'a>(repo: &'a Path, runtime: Option<&'a Path>) -> Result<Report<'a>> {
    let samples = ["cold", "first", "warm"]
        .into_iter()
        .map(|label| sample(repo, label, runtime))
        .collect::<Result<_>>()?;
    Ok(Report {
        schema_version: 1,
        repository: repository_path(repo)?,
        runtime,
        samples,
        baseline_comparison: Comparison {
            state: "unavailable",
            reason: "no comparable pre-collaboration baseline was supplied",
        },
        benefit_claim: "not_claimed",
    })
}

fn run(args: Arguments) -> Result<()> {
    let repo = match args.repo {
        Some(path) => path,
        None => env::current_dir()?,
    };
    let runtime = args.binary.or_else(|| {
        env::var_os("AI_COCKPIT_BIN")
            .filter(|value| !value.is_empty())
            .map(|value| argument_path(Path::new(&value)))
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&report(&repo, runtime.as_deref())?)?
    );
    Ok(())
}

fn main() -> ExitCode {
    match parse(env::args_os().skip(1)) {
        Ok(Some(args)) => match run(args) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        },
        Ok(None) => {
            println!(
                "{USAGE}\n\noptions:\n  -h, --help       show this help message and exit\n  --repo REPO\n  --binary BINARY"
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{USAGE}\n{error}");
            ExitCode::from(2)
        }
    }
}
