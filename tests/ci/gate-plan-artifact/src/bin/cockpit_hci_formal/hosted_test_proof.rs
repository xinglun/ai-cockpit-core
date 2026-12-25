use super::*;
#[path = "hosted_proof_rustup_bootstrap.rs"]
mod proof_launcher;

use std::ffi::OsString;
use std::io::Write;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn attest(args: impl Iterator<Item = OsString>) -> Result<bool> {
    ensure!(
        args.count() == 0,
        "hosted proofs do not accept local arguments"
    );
    run::require_verifier_host(env::consts::OS, env::consts::ARCH)?;
    let provider_workspace =
        PathBuf::from(env::var_os("GITHUB_WORKSPACE").context("proof source")?).canonicalize()?;
    let workspace = provider_workspace;
    let candidate = env::var("GITHUB_SHA")?;
    let workflow = env::var("GITHUB_WORKFLOW_SHA")?;
    ensure!(
        is_commit_id(&candidate) && workflow == candidate,
        "manual hosted proof executable and candidate must use the same workflow commit"
    );
    let selected = env::var("VERIFICATION_NATIVE_TARGET")?;
    let (run, attempt) =
        native_verification_dispatch::bind_hosted(&candidate, "release_tests", &selected)?;
    let provider_temp =
        PathBuf::from(env::var_os("RUNNER_TEMP").context("proof runner temp")?).canonicalize()?;
    let deadline = Deadline::after(Duration::from_secs(20));
    let git = |args: &[&str]| -> Result<String> {
        let mut command = Command::new("/usr/bin/git");
        command
            .env_clear()
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_NO_LAZY_FETCH", "1")
            .args(["--no-replace-objects", "-c", "core.fsmonitor=false"])
            .args(args)
            .current_dir(&workspace);
        let observed = check_output_until(&mut command, "hosted proof source", deadline)?;
        ensure!(
            observed.stderr.is_empty(),
            "inconclusive hosted proof source"
        );
        Ok(String::from_utf8(observed.stdout)?)
    };
    ensure!(
        git(&["rev-parse", "--verify", "HEAD^{commit}"])?.strip_suffix('\n')
            == Some(candidate.as_str())
            && git(&["rev-parse", "--show-toplevel"])?.strip_suffix('\n') == workspace.to_str()
            && git(&["status", "--porcelain=v1", "-z", "--untracked-files=all"])?.is_empty(),
        "hosted proof source is not the exact clean candidate"
    );
    let branch = env::var("VERIFICATION_DEFAULT_BRANCH")?;
    let default_ref = format!("refs/remotes/origin/{branch}^{{commit}}");
    let default = git(&["rev-parse", "--verify", &default_ref])?;
    let default = default
        .strip_suffix('\n')
        .context("proof default Git revision")?;
    ensure!(
        is_commit_id(default),
        "proof default Git revision is not exact"
    );
    let base = git(&["merge-base", "--all", default, &candidate])?;
    let tree = git(&["rev-parse", "--verify", "HEAD^{tree}"])?;
    let one_oid = |value: &str| -> Result<String> {
        let value = value
            .strip_suffix('\n')
            .context("proof Git object was incomplete")?;
        ensure!(
            is_commit_id(value),
            "proof Git object is absent or ambiguous"
        );
        Ok(value.to_owned())
    };
    let base = one_oid(&base)?;
    let tree = one_oid(&tree)?;
    let digest = |path| -> Result<String> {
        Ok(format!(
            "sha256:{:x}",
            Sha256::digest(exact_source_file(&workspace, path)?)
        ))
    };
    let manifest = digest(MANIFEST)?;
    let lock = digest("Cargo.lock")?;
    let launcher = proof_launcher::prepare(&provider_temp)?;
    let rustup = launcher.path().join("rustup");
    let rustup_digest = proof_launcher::RUSTUP_DIGEST;
    let scratch = proof_launcher::private_dir(&provider_temp, "cockpit-proof-tools-")?;
    let expires = SystemTime::now()
        .duration_since(UNIX_EPOCH)?
        .as_secs()
        .checked_add(900)
        .context("proof lease overflow")?
        .to_string();
    let prepared = tests_only_tool_lease::stage_reviewed_tools(
        [
            scratch.path().as_os_str().to_owned(),
            expires.into(),
            rustup.into_os_string(),
            rustup_digest.into(),
        ]
        .into_iter(),
    )?;
    launcher.close()?;
    let tools = prepared["tools"]
        .as_array()
        .context("missing prepared proof tools")?;
    let tool = tools
        .iter()
        .find(|entry| entry["id"] == "verus")
        .context("missing prepared Verus")?;
    let executable = tool["path"]
        .as_str()
        .context("missing prepared Verus path")?;
    let tool_digest = tool["sha256"]
        .as_str()
        .context("missing prepared Verus digest")?;
    let (complete, observed) = tests_only_owner::observe_local(
        [
            workspace.as_os_str().to_owned(),
            base.into(),
            candidate.clone().into(),
            tree.into(),
            manifest.into(),
            lock.into(),
            executable.into(),
            scratch.path().as_os_str().to_owned(),
            tool_digest.into(),
            rustup_digest.into(),
        ]
        .into_iter(),
    )?;
    let bytes = serde_json::to_vec(&json!({
        "kind":"hosted_release_proof_diagnostic_component",
        "candidateSha":candidate, "workflowSha":workflow, "run":run, "attempt":attempt,
        "proofHost":"x86_64-unknown-linux-gnu", "requestedTarget":selected,
        "formalAcceptance":false, "observed":observed
    }))?;
    ensure!(
        bytes.len() <= 1024 * 1024,
        "diagnostic proof evidence exceeded its bound"
    );
    scratch.close()?;
    let receipt = provider_temp.join("cockpit-hosted-test-proof.json");
    let mut file = tempfile::NamedTempFile::new_in(&provider_temp)?;
    file.write_all(&bytes)?;
    file.as_file().sync_all()?;
    file.persist_noclobber(receipt)
        .context("duplicate or unusable hosted proof diagnostic receipt")?;
    Ok(complete)
}

pub(super) fn run(args: impl Iterator<Item = OsString>) -> i32 {
    match attest(args) {
        Ok(true) => 0,
        Ok(false) => 1,
        Err(error) => {
            eprintln!("hosted release proof diagnostic refused: {error:#}");
            2
        }
    }
}
