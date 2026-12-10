use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, TimeZone, Utc};
use serde::Deserialize;
use std::{collections::BTreeSet, fs, path::Path, process::Command};

const ARCHIVE: &str = ".ai/work-items/archive";
const FIXTURE_MARKER: &str = ".cockpit-test-fixture-root";

#[derive(Deserialize)]
struct CargoMetadata {
    packages: Vec<Package>,
}

#[derive(Deserialize)]
struct Package {
    version: String,
    source: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecordTime {
    created_at: Option<String>,
}

pub(super) struct ReleaseCycle {
    release_tokens: [String; 2],
    first_release_record: Option<DateTime<Utc>>,
}

impl ReleaseCycle {
    pub(super) fn read(repo: &Path) -> Result<Self> {
        let metadata = if fixture_workspace(repo) {
            let path = repo.join("cargo-metadata.json");
            if path.is_file() {
                read_record(repo, &path).context("read offline fixture cargo metadata")?
            } else {
                cargo_metadata(repo)?
            }
        } else {
            cargo_metadata(repo)?
        };
        let metadata: CargoMetadata = serde_json::from_slice(&metadata)?;
        let versions: BTreeSet<_> = metadata
            .packages
            .into_iter()
            .filter(|package| package.source.is_none())
            .map(|package| package.version)
            .collect();
        ensure!(
            versions.len() == 1,
            "workspace versions are not singular: {versions:?}"
        );
        let version = versions
            .first()
            .expect("one workspace version")
            .to_ascii_lowercase();
        let mut cycle = Self {
            release_tokens: [
                format!("v{version}"),
                format!("v{}", version.replace('.', "-")),
            ],
            first_release_record: None,
        };
        let archive = repo.join(ARCHIVE);
        if archive.is_dir() {
            for record in fs::read_dir(&archive).context("read archived work items")? {
                let record = record?;
                let name = record.file_name();
                let Some(work_item) = name
                    .to_str()
                    .and_then(|name| name.strip_suffix(".contract.json"))
                else {
                    continue;
                };
                if cycle.is_release_item(work_item)
                    && let Some(time) = archive_time(repo, work_item)
                {
                    cycle.first_release_record = Some(
                        cycle
                            .first_release_record
                            .map_or(time, |first| first.min(time)),
                    );
                }
            }
        }
        Ok(cycle)
    }

    pub(super) fn require_current(&self, repo: &Path, work_item: &str) -> Result<()> {
        if self.is_release_item(work_item) {
            return Ok(());
        }
        let time = archive_time(repo, work_item)
            .context("legacy work item has no usable archive timestamp")?;
        ensure!(
            self.first_release_record.is_some_and(|first| time >= first),
            "historical work item precedes or has no current release cycle"
        );
        Ok(())
    }

    fn is_release_item(&self, work_item: &str) -> bool {
        let id = work_item.to_ascii_lowercase();
        self.release_tokens.iter().any(|token| id.contains(token))
    }
}

fn cargo_metadata(repo: &Path) -> Result<Vec<u8>> {
    let result = Command::new("cargo")
        .args([
            "metadata",
            "--locked",
            "--offline",
            "--format-version",
            "1",
            "--no-deps",
        ])
        .current_dir(repo)
        .output()
        .context("read workspace package versions")?;
    ensure!(
        result.status.success(),
        "cargo metadata: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    Ok(result.stdout)
}

fn fixture_workspace(repo: &Path) -> bool {
    let Ok(temp) = std::env::temp_dir().canonicalize() else {
        return false;
    };
    repo.parent().is_some_and(|parent| {
        parent != temp
            && parent.starts_with(temp)
            && fs::read(parent.join(FIXTURE_MARKER))
                .is_ok_and(|marker| marker == b"cockpit synthetic fixture workspace v1\n")
    })
}

fn archive_time(repo: &Path, work_item: &str) -> Option<DateTime<Utc>> {
    ["contract", "archive"].into_iter().find_map(|suffix| {
        let path = repo
            .join(ARCHIVE)
            .join(format!("{work_item}.{suffix}.json"));
        let record: RecordTime = serde_json::from_slice(&read_record(repo, &path).ok()?).ok()?;
        parse_time(&record.created_at?)
    })
}

fn parse_time(value: &str) -> Option<DateTime<Utc>> {
    if let Ok(time) = DateTime::parse_from_rfc3339(value) {
        return Some(time.with_timezone(&Utc));
    }
    let local = ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%d %H:%M:%S%.f"]
        .into_iter()
        .find_map(|format| NaiveDateTime::parse_from_str(value, format).ok())
        .or_else(|| {
            NaiveDate::parse_from_str(value, "%Y-%m-%d")
                .ok()?
                .and_hms_opt(0, 0, 0)
        })?;
    Local
        .from_local_datetime(&local)
        .earliest()
        .map(|time| time.with_timezone(&Utc))
}

fn read_record(repo: &Path, path: &Path) -> Result<Vec<u8>> {
    ensure!(
        fs::symlink_metadata(path)?.is_file() && path.canonicalize()?.starts_with(repo),
        "{} must be a regular repository file",
        path.display()
    );
    let bytes = fs::read(path)?;
    crate::reject_duplicate_json_keys(&bytes).map_err(anyhow::Error::msg)?;
    Ok(bytes)
}
