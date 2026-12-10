use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use anyhow::{Context, Result, anyhow, bail};
use clap::Parser;
use cockpit_cli::{
    INTERFACE_REFERENCE_BINARY_ENV, PUBLIC_CLI_INVENTORY_BEGIN, PUBLIC_CLI_INVENTORY_END,
};

use cockpit_interface::interface_description::{
    CAPABILITY_SHOW_SURFACE_VALUES, WORK_ITEM_OUTCOME_SURFACE,
};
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

const INVENTORY_MARKER_PREFIX: &str = "<!-- AI_COCKPIT_PUBLIC_CLI:";
const INTERFACE_MARKER_PREFIX: &str = "<!-- AI_COCKPIT_INTERFACE_FACTS:";

fn generated_region(
    document: &str,
    label: &str,
    begin: &str,
    end: &str,
) -> Result<Option<std::ops::Range<usize>>> {
    let mut starts = document.match_indices(begin);
    let mut ends = document.match_indices(end);
    let boundary = match (starts.next(), ends.next()) {
        (None, None) => return Ok(None),
        (None, Some(_)) => bail!("missing generated-region begin marker: {begin}"),
        (Some(_), None) => bail!("missing generated-region end marker: {end}"),
        (Some((start, _)), Some((finish, _))) if start + begin.len() <= finish => {
            let body = &document[start + begin.len()..finish];
            if body.contains(INTERFACE_MARKER_PREFIX) || body.contains(INVENTORY_MARKER_PREFIX) {
                bail!("overlapping generated regions: {label}");
            }
            start..finish + end.len()
        }
        _ => bail!("misordered generated-region markers: {label}"),
    };
    if starts.next().is_some() || ends.next().is_some() {
        bail!("duplicate generated-region markers: {label}");
    }
    Ok(Some(boundary))
}

fn interface_markers(surface: &str) -> (String, String) {
    (
        format!("{INTERFACE_MARKER_PREFIX}BEGIN {surface} -->"),
        format!("{INTERFACE_MARKER_PREFIX}END {surface} -->"),
    )
}

fn interface_region(document: &str, surface: &str) -> Result<Option<std::ops::Range<usize>>> {
    let (begin, end) = interface_markers(surface);
    generated_region(document, surface, &begin, &end)
}

fn inventory_region(document: &str) -> Result<Option<std::ops::Range<usize>>> {
    generated_region(
        document,
        "public CLI inventory",
        PUBLIC_CLI_INVENTORY_BEGIN,
        PUBLIC_CLI_INVENTORY_END,
    )
}

fn require_registered_markers(document: &str, relative: &str) -> Result<()> {
    for line in document.lines() {
        if line.contains(INVENTORY_MARKER_PREFIX)
            && !matches!(line, PUBLIC_CLI_INVENTORY_BEGIN | PUBLIC_CLI_INVENTORY_END)
        {
            bail!("unrecognized public CLI inventory marker in {relative}");
        }
        if line.contains(INTERFACE_MARKER_PREFIX)
            && !CAPABILITY_SHOW_SURFACE_VALUES.iter().any(|surface| {
                let (begin, end) = interface_markers(surface);
                line == begin || line == end
            })
        {
            bail!(
                "unregistered interface facts marker in {relative}; remove or migrate the obsolete generated region before refreshing"
            );
        }
    }
    Ok(())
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

fn interface_binary(repo: &Path) -> Result<PathBuf> {
    let filename = format!("ai-cockpit{}", env::consts::EXE_SUFFIX);
    if let Some(configured) = env::var_os(INTERFACE_REFERENCE_BINARY_ENV) {
        let path = PathBuf::from(configured);
        if !executable_file(&path) {
            bail!(
                "configured interface description binary is not executable: {}",
                path.display()
            );
        }
        return fs::canonicalize(path).context("resolve configured interface description binary");
    }
    let mut candidates = vec![
        repo.join("target/release").join(&filename),
        repo.join("target/debug").join(&filename),
    ];
    if let Ok(executable) = env::current_exe() {
        candidates.push(executable.with_file_name(filename));
    }
    let path = candidates
        .into_iter()
        .find(|candidate| executable_file(candidate))
        .ok_or_else(|| {
            anyhow!("build ai-cockpit from this source or set {INTERFACE_REFERENCE_BINARY_ENV}")
        })?;
    fs::canonicalize(path).context("resolve interface description binary")
}

fn render_from_binary(command: &mut Command, repo: &Path, language: &str) -> Result<String> {
    let output = command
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

fn render_interface(repo: &Path, binary: &Path, surface: &str, language: &str) -> Result<String> {
    render_from_binary(
        Command::new(binary)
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
            .arg(repo),
        repo,
        language,
    )
}

fn render_inventory(repo: &Path, binary: &Path, language: &str) -> Result<String> {
    render_from_binary(
        Command::new(binary).args([
            cockpit_cli::PUBLIC_CLI_REFERENCE_COMMAND,
            "--language",
            language,
        ]),
        repo,
        language,
    )
}

fn check_or_write(repo: &Path, check_only: bool) -> Result<i32> {
    let binary = interface_binary(repo)?;
    let mut drift = false;
    let mut updates = Vec::new();
    for (relative, language) in REFERENCES {
        let path = repo.join(relative);
        let document = fs::read_to_string(&path)
            .with_context(|| format!("read reference document {relative}"))?;
        require_registered_markers(&document, relative)?;
        let anchor = interface_region(&document, WORK_ITEM_OUTCOME_SURFACE)?.ok_or_else(|| {
            anyhow!("missing generated-region begin marker: {WORK_ITEM_OUTCOME_SURFACE}")
        })?;
        let mut edits = Vec::new();
        let actual_inventory = inventory_region(&document)?;
        let expected_inventory = render_inventory(repo, &binary, language)?;
        if inventory_region(&expected_inventory)? != Some(0..expected_inventory.len()) {
            bail!("invalid generated output for public CLI inventory in {language}");
        }
        if actual_inventory
            .as_ref()
            .map(|range| &document[range.clone()])
            != Some(expected_inventory.as_str())
        {
            drift = true;
            if check_only {
                eprintln!("generated public CLI inventory missing or drifted: {relative}");
            } else if let Some(range) = actual_inventory {
                edits.push((range, expected_inventory));
            } else {
                edits.push((
                    anchor.start..anchor.start,
                    format!("{expected_inventory}\n\n"),
                ));
            }
        }
        let mut additions = String::new();
        for surface in CAPABILITY_SHOW_SURFACE_VALUES {
            let actual = interface_region(&document, surface)?;
            let expected = render_interface(repo, &binary, surface, language)?;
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
            edits.sort_by_key(|(range, _)| std::cmp::Reverse((range.start, range.end)));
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
