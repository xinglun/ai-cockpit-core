use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use anyhow::{Context, Result, anyhow, bail};
use clap::Parser;

use cockpit_protocol::{CAPABILITY_SHOW_SURFACE_VALUES, WORK_ITEM_OUTCOME_SURFACE};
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

fn interface_region(document: &str, surface: &str) -> Result<Option<std::ops::Range<usize>>> {
    let begin = format!("<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN {surface} -->");
    let end = format!("<!-- AI_COCKPIT_INTERFACE_FACTS:END {surface} -->");
    let mut starts = document.match_indices(&begin);
    let mut ends = document.match_indices(&end);
    let boundary = match (starts.next(), ends.next()) {
        (None, None) => return Ok(None),
        (None, Some(_)) => bail!("missing generated-region begin marker: {begin}"),
        (Some(_), None) => bail!("missing generated-region end marker: {end}"),
        (Some((start, _)), Some((finish, _))) if start + begin.len() <= finish => {
            if document[start + begin.len()..finish].contains("<!-- AI_COCKPIT_INTERFACE_FACTS:") {
                bail!("overlapping generated regions: {surface}");
            }
            start..finish + end.len()
        }
        _ => bail!("misordered generated-region markers: {surface}"),
    };
    if starts.next().is_some() || ends.next().is_some() {
        bail!("duplicate generated-region markers: {surface}");
    }
    Ok(Some(boundary))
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

fn render_from_binary(binary: &Path, repo: &Path, surface: &str, language: &str) -> Result<String> {
    let output = Command::new(binary)
        .args([
            "capability",
            "show",
            "--surface",
            surface,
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

fn render(repo: &Path, binary: Option<&Path>, surface: &str, language: &str) -> Result<String> {
    if let Some(binary) = binary {
        return render_from_binary(binary, repo, surface, language);
    }
    let description = cockpit_protocol::interface_description_for_surface(surface)
        .ok_or_else(|| anyhow!("{surface} interface description is unavailable"))?;
    Ok(
        cockpit_protocol::render_interface_description_markdown(&description, language)
            .trim_end_matches('\n')
            .to_owned(),
    )
}

fn check_or_write(repo: &Path, check_only: bool) -> Result<i32> {
    let binary = interface_binary(repo);
    let mut drift = false;
    let mut updates = Vec::new();
    for (relative, language) in REFERENCES {
        let path = repo.join(relative);
        let document = fs::read_to_string(&path)
            .with_context(|| format!("read reference document {relative}"))?;
        let anchor = interface_region(&document, WORK_ITEM_OUTCOME_SURFACE)?.ok_or_else(|| {
            anyhow!("missing generated-region begin marker: {WORK_ITEM_OUTCOME_SURFACE}")
        })?;
        let mut edits = Vec::new();
        let mut additions = String::new();
        for surface in CAPABILITY_SHOW_SURFACE_VALUES {
            let actual = interface_region(&document, surface)?;
            let expected = render(repo, binary.as_deref(), surface, language)?;
            if interface_region(&expected, surface)? != Some(0..expected.len()) {
                bail!("invalid generated output for {surface} in {language}");
            }
            if let Some(range) = actual {
                if document[range.clone()] != expected {
                    drift = true;
                    if check_only {
                        eprintln!("generated interface facts drift: {relative}: {surface}");
                    } else {
                        edits.push((range, expected));
                    }
                }
            } else {
                drift = true;
                if check_only {
                    eprintln!("missing generated interface facts: {relative}: {surface}");
                } else {
                    additions.push_str("\n\n");
                    additions.push_str(&expected);
                }
            }
        }
        if !additions.is_empty() {
            edits.push((anchor.end..anchor.end, additions));
        }
        if !edits.is_empty() {
            let mut updated = document;
            edits.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
            for (range, text) in edits {
                updated.replace_range(range, &text);
            }
            updates.push((path, relative, updated));
        }
    }
    for (path, relative, updated) in updates {
        fs::write(&path, updated)
            .with_context(|| format!("write generated regions in {relative}"))?;
        println!("updated {relative}");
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
