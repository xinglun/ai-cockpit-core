use super::*;
use std::io::{Read, Seek, SeekFrom};

pub(super) const DOWNLOAD_DIR: &str = "cockpit-proof-review-download";
const PACKAGE_DIR: &str = "cockpit-proof-review-trust-package";
const ARCHIVE_LIMIT: u64 = 1024 * 1024 * 1024;
const EXTRACTED_LIMIT: u64 = 4 * ARCHIVE_LIMIT;
const ENTRY_LIMIT: usize = 500_000;
const MAX_SAFE_ACTION_ID: u64 = 9_007_199_254_740_991;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct TransportPins {
    authority_repository: String,
    authority_run_id: String,
    authority_artifact_id: String,
    authority_archive_sha256: String,
    pub(super) trust_manifest_sha256: String,
}

fn valid_repository(repository: &str) -> bool {
    let parts = repository.split('/').collect::<Vec<_>>();
    parts.len() == 2
        && parts.iter().all(|part| {
            !part.is_empty()
                && !matches!(*part, "." | "..")
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        })
}

fn valid_id(id: &str) -> bool {
    !id.starts_with('0')
        && id.bytes().all(|b| b.is_ascii_digit())
        && id
            .parse::<u64>()
            .is_ok_and(|id| id > 0 && id <= MAX_SAFE_ACTION_ID)
}

impl TransportPins {
    fn validate(&self, candidate_repository: &str) -> Result<()> {
        ensure!(
            valid_repository(&self.authority_repository)
                && valid_repository(candidate_repository)
                && !self
                    .authority_repository
                    .eq_ignore_ascii_case(candidate_repository)
                && valid_id(&self.authority_run_id)
                && valid_id(&self.authority_artifact_id)
                && is_sha(&self.authority_archive_sha256)
                && is_sha(&self.trust_manifest_sha256),
            "external proof review transport needs foreign authority repository, exact single run/artifact IDs and immutable SHA-256 pins"
        );
        Ok(())
    }

    pub(super) fn read() -> Result<Self> {
        let pins = Self {
            authority_repository: environment("HCI_AUTHORITY_REPOSITORY")?,
            authority_run_id: environment("HCI_AUTHORITY_RUN_ID")?,
            authority_artifact_id: environment("HCI_AUTHORITY_ARTIFACT_ID")?,
            authority_archive_sha256: environment("HCI_AUTHORITY_ARCHIVE_SHA256")?,
            trust_manifest_sha256: environment(MANIFEST_PIN)?,
        };
        pins.validate(&environment("GITHUB_REPOSITORY")?)?;
        Ok(pins)
    }

    pub(super) fn binding(&self) -> Result<String> {
        Ok(sha(&serde_json::to_vec(self)?))
    }

    pub(super) fn require_expected(&self) -> Result<()> {
        let expected = environment("HCI_EXPECTED_TRANSPORT_SHA256")?;
        ensure!(
            self.binding()? == expected,
            "external proof review artifact transport differs from the independently checked initial pins"
        );
        Ok(())
    }

    pub(super) fn outputs(&self) -> Result<()> {
        let mut output = fs::OpenOptions::new()
            .append(true)
            .open(environment("GITHUB_OUTPUT")?)?;
        writeln!(output, "authority_repository={}", self.authority_repository)?;
        writeln!(output, "authority_run_id={}", self.authority_run_id)?;
        writeln!(
            output,
            "authority_artifact_id={}",
            self.authority_artifact_id
        )?;
        writeln!(
            output,
            "authority_archive_sha256={}",
            self.authority_archive_sha256
        )?;
        writeln!(
            output,
            "trust_manifest_sha256={}",
            self.trust_manifest_sha256
        )?;
        writeln!(output, "transport_binding_sha256={}", self.binding()?)?;
        Ok(())
    }
}

fn temp_root(source: &Path) -> Result<PathBuf> {
    let temp = PathBuf::from(environment("RUNNER_TEMP")?).canonicalize()?;
    ensure!(
        !temp.starts_with(source) && !source.starts_with(&temp),
        "external proof review transport must be separate from candidate checkout"
    );
    Ok(temp)
}

pub(super) fn run_config(args: impl IntoIterator<Item = std::ffi::OsString>) -> Result<()> {
    let args = args.into_iter().collect::<Vec<_>>();
    let [source, phase] = args.as_slice() else {
        bail!("expected source root and initial/final transport phase");
    };
    let pins = TransportPins::read()?;
    ensure!(
        environment("HCI_AUTHORITY_TOKEN_PRESENT")? == "true",
        "independently approved authority artifact read-only credential is unavailable"
    );
    match phase.to_str() {
        Some("initial") => {}
        Some("final") => pins.require_expected()?,
        _ => bail!("invalid proof review artifact transport phase"),
    }
    let temp = temp_root(&Path::new(source).canonicalize()?)?;
    for name in [DOWNLOAD_DIR, PACKAGE_DIR] {
        ensure!(
            !temp.join(name).try_exists()?
                && fs::symlink_metadata(temp.join(name))
                    .is_err_and(|error| error.kind() == io::ErrorKind::NotFound),
            "proof review artifact transport destination already exists: {name}"
        );
    }
    pins.outputs()
}

fn archive_digest(file: &mut fs::File, deadline: Deadline) -> Result<String> {
    ensure!(
        file.metadata()?.is_file() && file.metadata()?.len() <= ARCHIVE_LIMIT,
        "external proof review ZIP exceeds archive byte bound"
    );
    file.seek(SeekFrom::Start(0))?;
    let mut hasher = Sha256::new();
    let mut total = 0u64;
    let mut buffer = [0u8; 64 * 1024];
    loop {
        ensure!(
            !deadline.reached(),
            "proof review ZIP digest deadline exhausted"
        );
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        total = total
            .checked_add(count as u64)
            .context("proof review ZIP size overflow")?;
        ensure!(
            total <= ARCHIVE_LIMIT,
            "external proof review ZIP exceeded archive byte bound during hashing"
        );
        hasher.update(&buffer[..count]);
    }
    file.seek(SeekFrom::Start(0))?;
    Ok(format!("sha256:{:x}", hasher.finalize()))
}

fn allowed_file(name: &str) -> bool {
    if [
        MANIFEST_FILE,
        EXTERNAL_VERIFIER,
        PROVENANCE_FILE,
        BASELINE_FILE,
        COVERAGE_FILE,
    ]
    .contains(&name)
    {
        return true;
    }
    if let Some(file) = name.strip_prefix("ledger/") {
        return file.strip_suffix(".json").is_some_and(|stem| {
            !stem.is_empty()
                && stem
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        });
    }
    name.strip_prefix("evidence/")
        .is_some_and(|blob| is_sha(&format!("sha256:{blob}")))
}

fn extract_verified_zip(
    file: &mut fs::File,
    destination: &Path,
    archive_pin: &str,
    deadline: Deadline,
) -> Result<()> {
    ensure!(
        archive_digest(file, deadline)? == archive_pin,
        "external proof review ZIP differs from independently pinned archive SHA-256"
    );
    let mut archive = zip::ZipArchive::new(&mut *file)
        .context("invalid independently pinned proof review ZIP")?;
    ensure!(
        !archive.is_empty() && archive.len() <= ENTRY_LIMIT,
        "invalid proof review ZIP entry count"
    );
    archive
        .validate_header_consistency()
        .context("invalid duplicate, overlapping or inconsistent proof review ZIP headers")?;
    ensure!(
        !deadline.reached(),
        "proof review ZIP header validation deadline exhausted"
    );

    fs::create_dir(destination)?;
    fs::create_dir(destination.join(LEDGER_DIRECTORY))?;
    fs::create_dir(destination.join(EVIDENCE_DIRECTORY))?;
    let mut seen = BTreeSet::new();
    let mut total = 0u64;
    let mut buffer = [0u8; 64 * 1024];
    for index in 0..archive.len() {
        ensure!(
            !deadline.reached(),
            "proof review ZIP extraction deadline exhausted"
        );
        let mut entry = archive.by_index(index)?;
        let name = entry.name()?.into_owned();
        let directory = entry.is_dir();
        ensure!(
            seen.insert(name.clone()),
            "duplicate proof review ZIP entry: {name}"
        );
        let type_bits = entry.unix_mode().unwrap_or(0) & 0o170000;
        ensure!(
            if directory {
                matches!(name.as_str(), "ledger/" | "evidence/")
                    && matches!(type_bits, 0 | 0o040000)
                    && entry.size() == 0
            } else {
                allowed_file(&name)
                    && entry.is_file()
                    && !entry.is_symlink()
                    && matches!(type_bits, 0 | 0o100000)
            },
            "unapproved or nonregular proof review ZIP entry: {name}"
        );
        if directory {
            continue;
        }
        let size = entry.size();
        total = total
            .checked_add(size)
            .context("proof review ZIP extracted size overflow")?;
        ensure!(
            size <= LIMIT && total <= EXTRACTED_LIMIT,
            "external proof review ZIP exceeds extracted byte bound"
        );
        let mut output = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(destination.join(&name))?;
        let mut written = 0u64;
        loop {
            ensure!(
                !deadline.reached(),
                "proof review ZIP extraction deadline exhausted"
            );
            let count = entry.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            written = written
                .checked_add(count as u64)
                .context("proof review ZIP entry size overflow")?;
            ensure!(
                written <= size,
                "proof review ZIP entry exceeds declared size: {name}"
            );
            output.write_all(&buffer[..count])?;
        }
        ensure!(written == size, "truncated proof review ZIP entry: {name}");
    }
    for required in [
        MANIFEST_FILE,
        EXTERNAL_VERIFIER,
        PROVENANCE_FILE,
        BASELINE_FILE,
        COVERAGE_FILE,
    ] {
        ensure!(
            seen.contains(required),
            "proof review ZIP lacks mandatory package file: {required}"
        );
    }
    drop(archive);
    ensure!(
        archive_digest(file, deadline)? == archive_pin,
        "external proof review ZIP changed while extracting"
    );
    Ok(())
}

pub(super) fn materialize(
    source: &Path,
    pins: &TransportPins,
    deadline: Deadline,
) -> Result<PathBuf> {
    pins.require_expected()?;
    let temp = temp_root(source)?;
    let download = directory(&temp, DOWNLOAD_DIR)?;
    let entries = fs::read_dir(&download)?.collect::<Result<Vec<_>, _>>()?;
    ensure!(
        entries.len() == 1,
        "exactly one raw authority artifact ZIP must be downloaded"
    );
    let path = entries[0].path();
    ensure!(
        path.canonicalize()? == path && fs::symlink_metadata(&path)?.is_file(),
        "authority ZIP must be a regular canonical file"
    );
    let mut file = fs::File::open(&path)?;
    let destination = temp.join(PACKAGE_DIR);
    extract_verified_zip(
        &mut file,
        &destination,
        &pins.authority_archive_sha256,
        deadline,
    )?;
    Ok(destination)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pins() -> TransportPins {
        TransportPins {
            authority_repository: "external-authority/approved-reviews".into(),
            authority_run_id: "15".into(),
            authority_artifact_id: "42".into(),
            authority_archive_sha256: sha(b"fixture archive"),
            trust_manifest_sha256: sha(b"fixture manifest"),
        }
    }

    #[test]
    fn transport_refuses_missing_or_ambiguous_pins_and_candidate_repository() {
        let mut pins = pins();
        assert!(pins.validate("candidate/project").is_ok());
        assert!(
            pins.validate("external-authority/APPROVED-reviews")
                .is_err()
        );
        pins.authority_artifact_id = "42,43".into();
        assert!(pins.validate("candidate/project").is_err());
        pins.authority_artifact_id = "042".into();
        assert!(pins.validate("candidate/project").is_err());
        pins.authority_artifact_id = "9007199254740992".into();
        assert!(pins.validate("candidate/project").is_err());
        pins.authority_artifact_id = "42".into();
        pins.authority_archive_sha256.clear();
        assert!(pins.validate("candidate/project").is_err());
    }

    fn fixture_archive(path: &Path, extra: Option<&str>) -> String {
        fixture_archive_options(path, extra, None, false)
    }

    fn fixture_archive_options(
        path: &Path,
        extra: Option<&str>,
        omit: Option<&str>,
        symlink: bool,
    ) -> String {
        let file = fs::File::create(path).unwrap();
        let mut archive = zip::ZipWriter::new(file);
        for name in [
            MANIFEST_FILE,
            EXTERNAL_VERIFIER,
            PROVENANCE_FILE,
            BASELINE_FILE,
            COVERAGE_FILE,
            "ledger/fixture.json",
            "evidence/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        ]
        .into_iter()
        .chain(extra)
        .filter(|name| Some(*name) != omit)
        {
            archive
                .start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            archive
                .write_all(b"synthetic transport fixture, not approval")
                .unwrap();
        }
        if symlink {
            archive
                .add_symlink(
                    "ledger/symlink.json",
                    "../outside",
                    zip::write::SimpleFileOptions::default(),
                )
                .unwrap();
        }
        let file = archive.finish().unwrap();
        file.sync_all().unwrap();
        archive_digest(
            &mut fs::File::open(path).unwrap(),
            Deadline::after(std::time::Duration::from_secs(5)),
        )
        .unwrap()
    }

    #[test]
    fn raw_zip_requires_exact_independent_digest_safe_paths_and_complete_file_roster() {
        let temp = tempfile::tempdir().unwrap();
        let archive = temp.path().join("fixture.zip");
        let valid = fixture_archive(&archive, None);
        let deadline = Deadline::after(std::time::Duration::from_secs(5));
        let destination = temp.path().join("package");
        assert!(
            extract_verified_zip(
                &mut fs::File::open(&archive).unwrap(),
                &destination,
                &sha(b"tampered"),
                deadline
            )
            .is_err()
        );
        assert!(!destination.exists());
        assert!(
            extract_verified_zip(
                &mut fs::File::open(&archive).unwrap(),
                &destination,
                &valid,
                deadline
            )
            .is_ok()
        );
        assert!(destination.join(MANIFEST_FILE).is_file());
        for (index, unsafe_name) in [
            "../escape",
            "ledger/../escape",
            "evidence/rogue",
            "unknown.txt",
        ]
        .iter()
        .enumerate()
        {
            let wrong = temp.path().join(format!("wrong-{index}.zip"));
            let pin = fixture_archive(&wrong, Some(unsafe_name));
            assert!(
                extract_verified_zip(
                    &mut fs::File::open(&wrong).unwrap(),
                    &temp.path().join(format!("refused-{index}")),
                    &pin,
                    deadline
                )
                .is_err()
            );
        }
        assert!(!temp.path().join("escape").exists());
        for (label, omit, symlink) in [
            ("missing", Some(BASELINE_FILE), false),
            ("symlink", None, true),
        ] {
            let wrong = temp.path().join(format!("{label}.zip"));
            let pin = fixture_archive_options(&wrong, None, omit, symlink);
            assert!(
                extract_verified_zip(
                    &mut fs::File::open(&wrong).unwrap(),
                    &temp.path().join(format!("{label}-refused")),
                    &pin,
                    deadline
                )
                .is_err()
            );
        }

        let duplicate = temp.path().join("duplicate.zip");
        fixture_archive(&duplicate, Some("ledger/another.json"));
        let mut bytes = fs::read(&duplicate).unwrap();
        let old = b"ledger/another.json";
        let new = b"ledger/fixture.json";
        let positions = bytes
            .windows(old.len())
            .enumerate()
            .filter_map(|(index, bytes)| (bytes == old).then_some(index))
            .collect::<Vec<_>>();
        assert_eq!(positions.len(), 2);
        for index in positions {
            bytes[index..index + old.len()].copy_from_slice(new);
        }
        fs::write(&duplicate, &bytes).unwrap();
        assert!(
            extract_verified_zip(
                &mut fs::File::open(&duplicate).unwrap(),
                &temp.path().join("duplicate-refused"),
                &sha(&bytes),
                deadline
            )
            .is_err(),
            "duplicate central directory names must not be silently deduplicated"
        );
    }
}
