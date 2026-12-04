use std::{
    env,
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    process::Command,
};

use crate::staged_attempt_provider::download_prior_attempt;
use crate::staged_attempt_validation::{
    Candidate, Check, LINUX_TARGET, Stage, file_sha256, read_regular_json, scoped_macos_target,
    supported_staged_target, valid_not_applicable, valid_previous_tag, valid_tag,
    validate_candidate_cache, validate_phase, validate_previous_cache,
};
use crate::{staged_acceptance_archive as archive, staged_acceptance_checksums as checksums};
use serde::Deserialize;
use serde_json::json;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

struct Inputs {
    repository: String,
    run_id: u64,
    attempt: u64,
    workflow_head: String,
    plan_digest: String,
    source_revision: String,
    target: String,
    from_tag: Option<String>,
    output_file: PathBuf,
    candidate: Candidate,
}

fn hex(value: &str, len: usize) -> bool {
    value.len() == len
        && value
            .bytes()
            .all(|ch| ch.is_ascii_digit() || (b'a'..=b'f').contains(&ch))
}

fn number(name: &str) -> Result<u64> {
    let value = env::var(name)?;
    if value.starts_with('0') || !value.bytes().all(|ch| ch.is_ascii_digit()) {
        return Err(format!("{name} is missing or malformed").into());
    }
    Ok(value.parse()?)
}

fn optional(name: &str) -> Option<String> {
    env::var(name).ok().filter(|value| !value.is_empty())
}

impl Inputs {
    fn load(stage: Stage) -> Result<Self> {
        let repository = env::var("GITHUB_REPOSITORY")?;
        if !repository.split_once('/').is_some_and(|(owner, repo)| {
            [owner, repo].into_iter().all(|component| {
                !component.is_empty()
                    && component
                        .bytes()
                        .all(|ch| ch.is_ascii_alphanumeric() || b"_.-".contains(&ch))
            })
        }) {
            return Err("GITHUB_REPOSITORY is missing or malformed".into());
        }
        let run_id = number("GITHUB_RUN_ID")?;
        let attempt = number("GITHUB_RUN_ATTEMPT")?;
        let workflow_head = env::var("GITHUB_SHA")?;
        let plan_digest = env::var("RELEASE_PLAN_DIGEST")?;
        let source_revision = env::var("RELEASE_SOURCE_REVISION")?;
        if !hex(&workflow_head, 40)
            || !hex(&source_revision, 40)
            || !plan_digest
                .strip_prefix("sha256:")
                .is_some_and(|value| hex(value, 64))
        {
            return Err("workflow head, ReleasePlan digest or source revision is malformed".into());
        }
        let target = env::var("RELEASE_ACCEPTANCE_TARGET").unwrap_or_else(|_| LINUX_TARGET.into());
        if !supported_staged_target(&target) {
            return Err("unsupported staged acceptance target".into());
        }
        let from_tag = optional("FROM_TAG");
        let output_file =
            PathBuf::from(optional("GITHUB_OUTPUT").ok_or("GITHUB_OUTPUT is required")?);
        let directory = match optional("CANDIDATE_DIR") {
            Some(path) => PathBuf::from(path),
            None => PathBuf::from(env::var("GITHUB_WORKSPACE")?).join("dist"),
        };
        let candidate = Candidate::load(
            &directory,
            &target,
            &source_revision,
            optional("TO_TAG").as_deref(),
        )?;
        if stage == Stage::Upgrade
            && scoped_macos_target(&target)
            && !valid_previous_tag(&candidate, from_tag.as_deref())
        {
            return Err(
                "scoped macOS N-1 acceptance requires a resolved predecessor Release tag".into(),
            );
        }
        Ok(Self {
            repository,
            run_id,
            attempt,
            workflow_head,
            plan_digest,
            source_revision,
            target,
            from_tag,
            output_file,
            candidate,
        })
    }

    fn phase(&self, stage: Stage, root: &Path) -> Check {
        validate_phase(stage, root, &self.candidate, self.from_tag.as_deref())
    }

    fn previous(&self, root: &Path) -> Check {
        validate_previous_cache(root, &self.candidate, self.from_tag.as_deref())
    }

    fn candidate_binding(&self) -> serde_json::Value {
        json!({"target": self.target, "tag": self.candidate.tag, "version": self.candidate.version,
            "manifestSha256": format!("sha256:{}", self.candidate.manifest_sha),
            "archive": self.candidate.archive, "archiveSha256": format!("sha256:{}", self.candidate.archive_sha)})
    }

    fn resume(&self, value: bool) -> Result<()> {
        writeln!(
            OpenOptions::new()
                .append(true)
                .create(true)
                .open(&self.output_file)?,
            "resume={value}"
        )?;
        Ok(())
    }
}

pub(crate) fn run(operation: &str, stage: &str, output: &Path) -> Result<()> {
    let stage = Stage::parse(stage)?;
    let inputs = Inputs::load(stage)?;
    match operation {
        "seal" => seal(stage, output, &inputs),
        "restore" => restore(stage, output, &inputs),
        "resolve-pair" if stage == Stage::Upgrade => resolve_pair(&inputs),
        "record-not-applicable" if stage == Stage::Upgrade => {
            record_not_applicable(output, &inputs)
        }
        _ => Err("unsupported staged acceptance artifact operation".into()),
    }
}

#[cfg(target_os = "linux")]
pub(crate) struct StagedExecution {
    pub(crate) repository: String,
    pub(crate) tag: String,
    pub(crate) target: String,
    pub(crate) directory: PathBuf,
    pub(crate) source: PathBuf,
    pub(crate) output: PathBuf,
    pub(crate) resume: bool,
}

#[cfg(target_os = "linux")]
pub(crate) fn execute(
    stage: &str,
    source: PathBuf,
    output: PathBuf,
) -> Result<std::process::ExitCode> {
    let stage = Stage::parse(stage)?;
    let inputs = Inputs::load(stage)?;
    if inputs.target != "x86_64-unknown-linux-gnu" {
        return Err("native staged workflow dispatcher requires the Linux acceptance route".into());
    }
    let revision = Command::new("git")
        .arg("-C")
        .arg(&source)
        .args(["rev-parse", "HEAD"])
        .output()?;
    if !revision.status.success()
        || String::from_utf8(revision.stdout)?.trim() != inputs.source_revision
    {
        return Err(
            "staged acceptance source checkout does not match the typed ReleasePlan".into(),
        );
    }
    let from_tag = inputs.from_tag;
    let run = StagedExecution {
        repository: inputs.repository,
        tag: inputs.candidate.tag.clone(),
        target: inputs.target,
        directory: inputs.candidate.directory().to_owned(),
        source,
        output,
        resume: matches!(env::var("RESUME_ACCEPTANCE").as_deref(), Ok("true")),
    };
    match stage {
        Stage::Acceptance => Ok(crate::adopter_install_entry::run_staged(run)?),
        Stage::Upgrade => {
            let from_tag = from_tag.ok_or("staged upgrade requires a previous Release tag")?;
            if !valid_tag(&from_tag) || !compare_tags(&from_tag, &run.tag).is_lt() {
                return Err("staged N-1 must be older than candidate".into());
            }
            Ok(crate::adopter_upgrade_entry::run_staged(run, from_tag)?)
        }
    }
}

#[derive(Deserialize)]
struct PublishedRelease {
    tag_name: String,
    draft: bool,
    prerelease: bool,
}

fn compare_tags(left: &str, right: &str) -> std::cmp::Ordering {
    let left = left.trim_start_matches('v').split('.');
    let right = right.trim_start_matches('v').split('.');
    left.zip(right)
        .map(|(a, b)| {
            let a = a.trim_start_matches('0');
            let b = b.trim_start_matches('0');
            a.len().cmp(&b.len()).then_with(|| a.cmp(b))
        })
        .find(|order| !order.is_eq())
        .unwrap_or(std::cmp::Ordering::Equal)
}

fn latest_previous(releases: &[Vec<PublishedRelease>], candidate: &str) -> Option<String> {
    releases
        .iter()
        .flatten()
        .filter(|release| !release.prerelease && !release.draft && valid_tag(&release.tag_name))
        .map(|release| release.tag_name.as_str())
        .filter(|tag| compare_tags(tag, candidate).is_lt())
        .max_by(|a, b| compare_tags(a, b).then_with(|| a.cmp(b)))
        .map(str::to_owned)
}

fn resolve_pair(input: &Inputs) -> Result<()> {
    let candidate = &input.candidate.tag;
    let dispatch = env::var("EVENT_NAME")? == "workflow_dispatch";
    if dispatch && optional("INPUT_TO_TAG").is_some_and(|tag| tag != *candidate) {
        return Err("manual to_tag does not match staged candidate identity".into());
    }
    let previous = if let Some(tag) = dispatch.then(|| optional("INPUT_FROM_TAG")).flatten() {
        if !valid_tag(&tag) || tag == *candidate {
            return Err("invalid staged N-1 pair".into());
        }
        if !compare_tags(&tag, candidate).is_lt() {
            return Err("staged N-1 must be older than candidate".into());
        }
        Some(tag)
    } else {
        let endpoint = format!("repos/{}/releases", input.repository);
        let output = Command::new("gh")
            .args(["api", "--paginate", "--slurp", &endpoint])
            .output()?;
        if !output.status.success() {
            return Err(format!(
                "could not list published Releases: {}",
                String::from_utf8_lossy(&output.stderr)
            )
            .into());
        }
        let releases: Vec<Vec<PublishedRelease>> = serde_json::from_slice(&output.stdout)?;
        if releases.is_empty()
            || dispatch
                && releases.iter().flatten().any(|release| {
                    release.tag_name.is_empty() || !release.draft && release.tag_name != *candidate
                })
        {
            return Err(
                "from_tag cannot be omitted without a verified first-release inventory".into(),
            );
        }
        latest_previous(&releases, candidate)
    };
    let mut outputs = OpenOptions::new().append(true).open(&input.output_file)?;
    writeln!(
        outputs,
        "from_tag={}",
        previous.as_deref().unwrap_or_default()
    )?;
    writeln!(outputs, "to_tag={candidate}")?;
    Ok(())
}

fn record_not_applicable(output: &Path, input: &Inputs) -> Result<()> {
    if input.from_tag.is_some() || input.target != "x86_64-unknown-linux-gnu" {
        return Err(
            "no-predecessor receipt requires the staged Linux route with no previous tag".into(),
        );
    }
    fs::create_dir_all(output)?;
    if !fs::symlink_metadata(output)?.is_dir() {
        return Err("acceptance output directory is missing or symlinked".into());
    }
    let receipt = output.join("acceptance.json");
    if !valid_not_applicable(output, &input.candidate) {
        let mut file = fs::File::create_new(&receipt)?;
        serde_json::to_writer_pretty(
            &mut file,
            &json!({
                "schemaVersion": 1,
                "releasePublished": false,
                "stagedCandidate": true,
                "adopterAcceptance": "not_applicable",
                "fromTag": null,
                "toTag": input.candidate.tag,
                "target": input.target,
                "reason": "no previous published Release",
            }),
        )?;
        writeln!(file)?;
        file.sync_all()?;
    }
    let mut sums = tempfile::NamedTempFile::new_in(output)?;
    writeln!(sums, "{}  acceptance.json", file_sha256(&receipt)?)?;
    sums.as_file().sync_all()?;
    sums.persist(output.join("SHA256SUMS"))?;
    Ok(())
}

fn seal(stage: Stage, output: &Path, input: &Inputs) -> Result<()> {
    if !fs::symlink_metadata(output)?.is_dir() {
        return Err("acceptance output directory is missing or symlinked".into());
    }
    let (state, reason) = if stage == Stage::Upgrade && input.from_tag.is_none() {
        if !valid_not_applicable(output, &input.candidate) {
            return Err("previous Release tag is empty but the N-1 not-applicable receipt is missing or mismatched".into());
        }
        (
            "not_applicable",
            Some("no earlier public Release exists for N-1 acceptance"),
        )
    } else {
        if stage == Stage::Upgrade
            && !valid_previous_tag(&input.candidate, input.from_tag.as_deref())
        {
            return Err("resolved previous Release tag is malformed".into());
        }
        match input.phase(stage, output) {
            Check::Incomplete => (
                "incomplete",
                Some("acceptance identity, receipt, or final result was not persisted"),
            ),
            Check::Invalid => (
                "invalid",
                Some("acceptance phase identity or receipt does not match the current candidate"),
            ),
            Check::Ready => match validate_candidate_cache(stage, output, &input.candidate) {
                Check::Incomplete => (
                    "incomplete",
                    Some("candidate resume cache was not persisted"),
                ),
                Check::Invalid => (
                    "invalid",
                    Some("candidate resume cache differs from the current candidate artifact"),
                ),
                Check::Ready if stage == Stage::Upgrade => match input.previous(output) {
                    Check::Incomplete => (
                        "incomplete",
                        Some("previous Release resume cache was not persisted"),
                    ),
                    Check::Invalid => (
                        "invalid",
                        Some("previous Release resume cache does not match the recorded identity"),
                    ),
                    Check::Ready => ("ready", None),
                },
                Check::Ready => ("ready", None),
            },
        }
    };
    let phase = output.join("phase-identity.json");
    let phase_digest = if fs::symlink_metadata(&phase).is_ok_and(|info| info.is_file()) {
        Some(format!("sha256:{}", file_sha256(&phase)?))
    } else {
        None
    };
    let binding = json!({
        "schemaVersion":1,"kind":"staged_release_attempt_artifact","stage":stage.as_str(),
        "state":state,"reason":reason,"run":{"id":input.run_id,"attempt":input.attempt},
        "workflowHead":input.workflow_head,"planDigest":input.plan_digest,"releaseSourceRevision":input.source_revision,
        "candidate":input.candidate_binding(),"previousTag":input.from_tag,"phaseIdentitySha256":phase_digest,
    });
    let mut file = tempfile::NamedTempFile::new_in(output)?;
    serde_json::to_writer_pretty(&mut file, &binding)?;
    writeln!(file)?;
    file.persist(output.join("phase-binding.json"))?;
    checksums::run(output, checksums::ChecksumMode::Write)?;
    if state == "invalid" {
        return Err(reason
            .unwrap_or("invalid staged acceptance evidence")
            .into());
    }
    println!(
        "sealed {state} staged acceptance evidence for {}",
        stage.as_str()
    );
    Ok(())
}

fn restore(stage: Stage, output: &Path, input: &Inputs) -> Result<()> {
    fs::create_dir_all(output)?;
    if !fs::symlink_metadata(output)?.is_dir() || fs::read_dir(output)?.next().is_some() {
        return Err("restore destination must be empty and a regular directory".into());
    }
    if input.attempt == 1 {
        return input.resume(false);
    }
    let output = output.canonicalize()?;
    let parent = output.parent().ok_or("restore destination has no parent")?;
    let scratch = tempfile::tempdir_in(parent)?;
    let zip = scratch.path().join("artifact.zip");
    let prior_attempt = input.attempt - 1;
    if !download_prior_attempt(
        &input.repository,
        input.run_id,
        prior_attempt,
        &input.workflow_head,
        stage.as_str(),
        stage.artifact_prefix(),
        &zip,
    )? {
        return input.resume(false);
    }
    let directory = scratch.path().join("download");
    fs::create_dir(&directory)?;
    archive::extract(&zip, &directory).map_err(|error| {
        format!("exact prior-attempt artifact archive is invalid or unsafe to extract: {error}")
    })?;
    checksums::run(&directory, checksums::ChecksumMode::Verify).map_err(|error| {
        format!("artifact checksum set is missing, unsafe, incomplete, or invalid: {error}")
    })?;
    archive::verify_attempt_binding(&directory, stage.as_str(), prior_attempt)?;
    let binding = read_regular_json(&directory.join("phase-binding.json"))?;
    let mut candidate = binding["candidate"].clone();
    if input.target == "x86_64-unknown-linux-gnu"
        && let Some(values) = candidate.as_object_mut()
        && !values.contains_key("target")
    {
        values.insert("target".into(), json!(input.target));
    }
    let expected = input.candidate_binding();
    if expected
        .as_object()
        .unwrap()
        .iter()
        .any(|(key, value)| candidate.get(key) != Some(value))
        || binding["previousTag"] != json!(input.from_tag)
    {
        return Err(
            "artifact phase binding candidate identity does not match the current release inputs"
                .into(),
        );
    }
    if binding["state"] == "not_applicable" {
        if stage != Stage::Upgrade || input.from_tag.is_some() {
            return Err(
                "not-applicable artifact is incompatible with the resolved N-1 input".into(),
            );
        }
        if !valid_not_applicable(&directory, &input.candidate) {
            return Err(
                "not-applicable artifact receipt does not match the current candidate".into(),
            );
        }
    } else {
        if stage == Stage::Upgrade
            && !valid_previous_tag(&input.candidate, input.from_tag.as_deref())
        {
            return Err("resolved previous Release tag is missing or malformed".into());
        }
        if !matches!(input.phase(stage, &directory), Check::Ready) {
            return Err(
                "artifact phase receipts or acceptance result are incomplete or mismatched".into(),
            );
        }
        if binding["phaseIdentitySha256"]
            != format!(
                "sha256:{}",
                file_sha256(&directory.join("phase-identity.json"))?
            )
        {
            return Err("artifact binding does not match the stored phase identity bytes".into());
        }
        if !matches!(
            validate_candidate_cache(stage, &directory, &input.candidate),
            Check::Ready
        ) {
            return Err(
                "artifact cached candidate manifest or archive differs from the current candidate"
                    .into(),
            );
        }
        if stage == Stage::Upgrade && !matches!(input.previous(&directory), Check::Ready) {
            return Err(
                "artifact cached previous Release does not match its acceptance identity".into(),
            );
        }
    }
    fs::rename(&directory, &output)?;
    input.resume(true)?;
    println!(
        "restored the verified {} artifact from attempt {prior_attempt}",
        stage.as_str()
    );
    Ok(())
}

#[cfg(test)]
mod release_pair_tests {
    use super::*;

    #[test]
    fn staged_pair_uses_latest_earlier_public_release_across_pages() {
        let pages: Vec<Vec<PublishedRelease>> = serde_json::from_str(
            r#"[
            [{"tag_name":"v1.2.9","draft":false,"prerelease":false},
             {"tag_name":"v1.2.30","draft":true,"prerelease":false}],
            [{"tag_name":"v1.2.20","draft":false,"prerelease":false},
             {"tag_name":"v1.2.21","draft":false,"prerelease":true},
             {"tag_name":"v2.0.0","draft":false,"prerelease":false}]
        ]"#,
        )
        .unwrap();
        assert_eq!(
            latest_previous(&pages, "v1.2.25").as_deref(),
            Some("v1.2.20")
        );
        assert_eq!(
            latest_previous(&pages, "v1.2.20").as_deref(),
            Some("v1.2.9")
        );
        assert_eq!(latest_previous(&pages, "v1.2.9"), None);
    }

    #[test]
    fn absent_predecessor_writes_idempotent_bound_acceptance_and_checksum() {
        let scratch = tempfile::tempdir().unwrap();
        let candidate_dir = scratch.path().join("candidate");
        fs::create_dir(&candidate_dir).unwrap();
        let target = "x86_64-unknown-linux-gnu";
        let tag = "v1.2.3";
        let archive = format!("ai-cockpit-{tag}-{target}.tar.gz");
        let source = "a".repeat(40);
        let archive_path = candidate_dir.join(&archive);
        fs::write(&archive_path, b"opaque staged artifact fixture").unwrap();
        let digest = file_sha256(&archive_path).unwrap();
        fs::write(
            candidate_dir.join("SHA256SUMS"),
            format!("{digest}  {archive}\n"),
        )
        .unwrap();
        fs::write(
            candidate_dir.join("release-manifest.json"),
            serde_json::to_vec(&json!({"tag":tag,"version":"1.2.3","commit":source,
                "artifacts":[{"target":target,"archive":{"filename":archive,"sha256":digest}}]}))
            .unwrap(),
        )
        .unwrap();
        let candidate = Candidate::load(&candidate_dir, target, &source, Some(tag)).unwrap();
        let inputs = Inputs {
            repository: "test/repo".into(),
            run_id: 1,
            attempt: 1,
            workflow_head: source.clone(),
            plan_digest: format!("sha256:{}", "0".repeat(64)),
            source_revision: source,
            target: target.into(),
            from_tag: None,
            output_file: scratch.path().join("github-output"),
            candidate,
        };
        let output = scratch.path().join("output");
        record_not_applicable(&output, &inputs).unwrap();
        assert!(valid_not_applicable(&output, &inputs.candidate));
        let receipt = output.join("acceptance.json");
        let original = fs::read(&receipt).unwrap();
        record_not_applicable(&output, &inputs).unwrap();
        assert_eq!(fs::read(&receipt).unwrap(), original);
        assert_eq!(
            fs::read_to_string(output.join("SHA256SUMS")).unwrap(),
            format!("{}  acceptance.json\n", file_sha256(&receipt).unwrap())
        );
    }
}
