use cockpit_protocol::source_coverage::SourceCoverageGap;
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CoverageScope {
    Packages(Vec<String>),
    Workspace,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoveragePlan {
    pub scope: CoverageScope,
    pub source_paths: Vec<String>,
}

pub fn plan(changed: &[String]) -> Option<CoveragePlan> {
    let mut packages = BTreeSet::new();
    let mut source_paths = BTreeSet::new();
    let mut workspace = false;
    for path in changed {
        if matches!(
            path.as_str(),
            "Cargo.toml"
                | "Cargo.lock"
                | "rust-toolchain"
                | "rust-toolchain.toml"
                | ".cargo/config"
                | ".cargo/config.toml"
        ) {
            workspace = true;
        }
        let Some((package, relative)) = path
            .strip_prefix("crates/")
            .and_then(|path| path.split_once('/'))
        else {
            continue;
        };
        if !package.starts_with("cockpit-")
            || !package
                .bytes()
                .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == b'-')
        {
            continue;
        }
        if relative == "Cargo.toml"
            || relative == "build.rs"
            || (relative.starts_with("src/") && relative.ends_with(".rs"))
        {
            packages.insert(package.to_owned());
        }
        if relative.starts_with("src/") && relative.ends_with(".rs") {
            source_paths.insert(path.clone());
        }
    }
    let scope = if workspace {
        CoverageScope::Workspace
    } else if packages.is_empty() {
        return None;
    } else {
        CoverageScope::Packages(packages.into_iter().collect())
    };
    Some(CoveragePlan {
        scope,
        source_paths: source_paths.into_iter().collect(),
    })
}

#[derive(Deserialize)]
struct Report {
    #[serde(rename = "type")]
    kind: String,
    data: Vec<Dataset>,
}

#[derive(Deserialize)]
struct Dataset {
    files: Vec<FileReport>,
}

#[derive(Deserialize)]
struct FileReport {
    filename: String,
    summary: FileSummary,
}

#[derive(Deserialize)]
struct FileSummary {
    lines: LineSummary,
}

#[derive(Deserialize)]
struct LineSummary {
    count: u64,
    covered: u64,
}

pub struct CoverageReview {
    pub measured_files: usize,
    pub gaps: Vec<SourceCoverageGap>,
}

pub fn review_report(
    root: &Path,
    changed: &[String],
    bytes: &[u8],
) -> Result<CoverageReview, &'static str> {
    let report: Report = serde_json::from_slice(bytes).map_err(|_| "invalid LLVM report")?;
    let [dataset] = report.data.as_slice() else {
        return Err("expected one LLVM coverage dataset");
    };
    if report.kind != "llvm.coverage.json.export" || dataset.files.is_empty() {
        return Err("LLVM coverage data missing");
    }
    let paths: BTreeMap<_, _> = changed.iter().map(|path| (root.join(path), path)).collect();
    let mut counts = BTreeMap::new();
    for item in &dataset.files {
        let Some(path) = paths.get(Path::new(&item.filename)) else {
            continue;
        };
        let Some(count) = item
            .summary
            .lines
            .count
            .checked_sub(item.summary.lines.covered)
        else {
            return Err("invalid LLVM coverage totals");
        };
        if counts
            .insert(*path, (item.summary.lines.count != 0).then_some(count))
            .is_some()
        {
            return Err("duplicate changed file in LLVM report");
        }
    }
    let mut measured_files = 0;
    let gaps = changed
        .iter()
        .filter_map(|path| {
            let uncovered_lines = counts.get(path).copied().flatten();
            measured_files += usize::from(uncovered_lines.is_some());
            (uncovered_lines != Some(0)).then(|| SourceCoverageGap {
                path: path.clone(),
                uncovered_lines,
            })
        })
        .collect();
    Ok(CoverageReview {
        measured_files,
        gaps,
    })
}

pub fn admitted_packages(receipt: &crate::VerificationReceipt) -> Option<&[String]> {
    use cockpit_protocol::VerificationStage;
    let plan = receipt.plan_receipt.as_ref()?;
    let manifest = plan.coverage_manifest.as_ref()?;
    if !receipt.passed
        || !matches!(
            plan.stage,
            VerificationStage::Task | VerificationStage::PreCi
        )
        || manifest.source_program != "cargo"
        || manifest.source_args.first().is_none_or(|arg| arg != "test")
        || !manifest.source_args.iter().any(|arg| arg == "--workspace")
        || !manifest.source_args.iter().any(|arg| arg == "--locked")
        || manifest.source_args[1..].iter().any(|arg| {
            !matches!(
                arg.as_str(),
                "--workspace" | "--locked" | "--offline" | "--quiet" | "-q"
            )
        })
        || manifest.validate().is_err()
    {
        return None;
    }
    for (node, digest) in manifest.node_ids.iter().zip(&manifest.command_digests) {
        if !receipt.execution_records.iter().any(|record| {
            record.node_id == *node
                && record.command_digest == *digest
                && record.passed
                && record.spawned
        }) {
            return None;
        }
    }
    Some(&manifest.workspace_members)
}
