use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use anyhow::{Context, Result, anyhow, bail};
use clap::Parser;

const BEGIN: &str = "<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN work-item-outcome -->";
const END: &str = "<!-- AI_COCKPIT_INTERFACE_FACTS:END work-item-outcome -->";
const REFERENCES: [(&str, &str); 3] = [
    ("docs/reference/commands.md", "en"),
    ("docs/reference/commands.zh-CN.md", "zh-CN"),
    ("docs/reference/commands.ja.md", "ja"),
];

#[derive(Parser)]
#[command(name = "cockpit-interface-references")]
struct Arguments {
    #[arg(long)]
    repo: PathBuf,
    #[arg(long, conflicts_with = "write")]
    check: bool,
    #[arg(long, conflicts_with = "check")]
    write: bool,
}

fn interface_region(document: &str) -> Result<(usize, usize, &str)> {
    let start = document
        .find(BEGIN)
        .ok_or_else(|| anyhow!("missing generated-region begin marker: {BEGIN}"))?;
    let end_marker = document[start..]
        .find(END)
        .map(|offset| start + offset)
        .ok_or_else(|| anyhow!("missing generated-region end marker: {END}"))?;
    let end = end_marker + END.len();
    Ok((start, end, &document[start..end]))
}

fn executable_file(path: &Path) -> bool {
    let Ok(metadata) = fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    let is_executable = {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    };
    #[cfg(not(unix))]
    let is_executable = true;
    metadata.is_file() && is_executable
}

fn interface_binary(repo: &Path) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(configured) = env::var_os("AI_COCKPIT_INTERFACE_DESCRIPTION_BIN") {
        candidates.push(PathBuf::from(configured));
    }
    candidates.extend([
        repo.join("target/release/ai-cockpit"),
        repo.join("target/debug/ai-cockpit"),
    ]);
    candidates
        .into_iter()
        .find(|candidate| executable_file(candidate))
}

fn render_from_binary(binary: &Path, repo: &Path, language: &str) -> Result<String> {
    let output = Command::new(binary)
        .args([
            "capability",
            "show",
            "--surface",
            "work-item-outcome",
            "--format",
            "markdown",
            "--language",
            language,
            "--repo",
        ])
        .arg(repo)
        .current_dir(repo)
        .output()
        .with_context(|| format!("run interface description command for {language}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8(output.stderr)
            .context("decode interface description stderr as UTF-8")?;
        let stdout = String::from_utf8(output.stdout)
            .context("decode interface description stdout as UTF-8")?;
        let detail = if stderr.trim().is_empty() {
            stdout.trim()
        } else {
            stderr.trim()
        };
        bail!(
            "interface description command failed for {language}{}",
            if detail.is_empty() {
                String::new()
            } else {
                format!(": {detail}")
            }
        );
    }
    Ok(String::from_utf8(output.stdout)
        .context("decode interface description stdout as UTF-8")?
        .trim_end_matches('\n')
        .to_owned())
}

fn render(repo: &Path, language: &str) -> Result<String> {
    if let Some(binary) = interface_binary(repo) {
        return render_from_binary(&binary, repo, language);
    }
    let description = cockpit_protocol::interface_description_for_surface("work-item-outcome")
        .ok_or_else(|| anyhow!("work-item-outcome interface description is unavailable"))?;
    Ok(
        cockpit_protocol::render_interface_description_markdown(&description, language)
            .trim_end_matches('\n')
            .to_owned(),
    )
}

fn check_or_write(repo: &Path, check_only: bool) -> Result<i32> {
    let mut drift = false;
    for (relative, language) in REFERENCES {
        let path = repo.join(relative);
        let document = fs::read_to_string(&path)
            .with_context(|| format!("read reference document {relative}"))?;
        let (start, end, actual) = interface_region(&document)?;
        let expected = render(repo, language)?;
        if actual != expected {
            drift = true;
            if check_only {
                eprintln!("generated interface facts drift: {relative}");
            } else {
                let mut updated = String::with_capacity(document.len() + expected.len());
                updated.push_str(&document[..start]);
                updated.push_str(&expected);
                updated.push_str(&document[end..]);
                fs::write(&path, updated)
                    .with_context(|| format!("write generated region in {relative}"))?;
                println!("updated {relative}");
            }
        }
    }
    if check_only && drift { Ok(1) } else { Ok(0) }
}

fn run() -> Result<i32> {
    let args = Arguments::parse();
    let repo = fs::canonicalize(&args.repo).context("resolve repository path")?;
    check_or_write(&repo, args.check || !args.write)
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => ExitCode::from(code as u8),
        Err(error) => {
            eprintln!("interface reference generation failed: {error:#}");
            ExitCode::from(2)
        }
    }
}
