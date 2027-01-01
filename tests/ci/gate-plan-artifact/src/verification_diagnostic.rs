use anyhow::{Context as _, Result, ensure};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    env,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, ExitStatus},
    sync::Mutex,
};

#[derive(Clone, Copy, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Mode {
    Ordinary,
    ReleaseTests,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Context {
    mode: Mode,
    pub(super) candidate_sha: String,
    workflow_sha: String,
    run_id: u64,
    run_attempt: u64,
    platform: &'static str,
}

fn exact_oid(value: &str) -> bool {
    cockpit_release_platform_verifier::shared_lower_hex::has_width(value, &[40, 64])
}

#[path = "../../native_verification_parallel.rs"]
mod parallel;

impl Context {
    fn parse(
        platform: &'static str,
        read: impl Fn(&str) -> Option<String>,
        payload: &Value,
    ) -> Result<Self> {
        let value = |key| read(key).with_context(|| format!("missing diagnostic context {key}"));
        ensure!(
            value("GITHUB_ACTIONS")? == "true"
                && value("GITHUB_EVENT_NAME")? == "workflow_dispatch"
                && value("GITHUB_REF_TYPE")? == "branch"
                && value("RUNNER_ENVIRONMENT")? == "github-hosted",
            "native diagnostics require a GitHub-hosted manual branch event"
        );
        let owner = value("GITHUB_REPOSITORY_OWNER")?;
        let repo = value("GITHUB_REPOSITORY")?;
        ensure!(
            !owner.is_empty()
                && repo
                    .split_once('/')
                    .is_some_and(|(namespace, name)| namespace == owner && !name.is_empty())
                && value("GITHUB_ACTOR")? == owner
                && value("GITHUB_TRIGGERING_ACTOR")? == owner
                && payload["repository"]["full_name"] == repo.as_str()
                && payload["repository"]["owner"]["login"] == owner.as_str()
                && payload["sender"]["login"] == owner.as_str(),
            "native diagnostics are available only to the repository owner"
        );
        let mode_name = value("AI_COCKPIT_VERIFICATION_MODE")?;
        let mode = match mode_name.as_str() {
            "ordinary" => Mode::Ordinary,
            "release_tests" => Mode::ReleaseTests,
            _ => anyhow::bail!("unregistered diagnostic mode"),
        };
        let candidate_sha = value("AI_COCKPIT_VERIFICATION_CANDIDATE_SHA")?;
        let workflow_sha = value("GITHUB_WORKFLOW_SHA")?;
        let reference = value("GITHUB_REF")?;
        let event_ref = payload["ref"]
            .as_str()
            .context("missing native diagnostic branch")?;
        ensure!(
            reference.strip_prefix("refs/heads/").is_some_and(
                |branch| !branch.is_empty() && (event_ref == branch || event_ref == reference)
            ) && payload["inputs"]["mode"] == mode_name
                && payload["inputs"]["candidate_sha"] == candidate_sha
                && (payload["inputs"]["native_target"] == platform
                    || parallel::matches_parallel_release_host(
                        &value("VERIFICATION_COMMON_COMPONENT")?,
                        &mode_name,
                        &payload["inputs"]["native_target"],
                        &value("VERIFICATION_NATIVE_TARGET")?,
                        platform,
                        (&value("GITHUB_WORKFLOW_REF")?, &repo, &reference),
                    )),
            "native diagnostic dispatch inputs differ from effective execution"
        );
        ensure!(
            exact_oid(&candidate_sha)
                && exact_oid(&workflow_sha)
                && candidate_sha == value("GITHUB_SHA")?,
            "native diagnostics require immutable candidate and workflow revisions"
        );
        let run_number = |key| -> Result<u64> {
            let number: u64 = value(key)?
                .parse()
                .with_context(|| format!("invalid diagnostic context {key}"))?;
            ensure!(number != 0, "zero diagnostic workflow identity");
            Ok(number)
        };
        Ok(Self {
            mode,
            candidate_sha,
            workflow_sha,
            run_id: run_number("GITHUB_RUN_ID")?,
            run_attempt: run_number("GITHUB_RUN_ATTEMPT")?,
            platform,
        })
    }

    pub(super) fn read(platform: &'static str) -> Result<Self> {
        const MAX_EVENT_BYTES: u64 = 1024 * 1024;
        let event = PathBuf::from(
            env::var_os("GITHUB_EVENT_PATH").context("missing GitHub dispatch event file")?,
        );
        let provider_temp = fs::canonicalize(
            env::var_os("RUNNER_TEMP").context("missing native diagnostic provider temp")?,
        )?;
        let metadata = fs::symlink_metadata(&event)?;
        ensure!(
            event.is_absolute()
                && metadata.file_type().is_file()
                && metadata.len() <= MAX_EVENT_BYTES
                && fs::canonicalize(&event)?.starts_with(&provider_temp),
            "native diagnostic dispatch event is not a bounded provider file"
        );
        let mut bytes = Vec::new();
        File::open(event)?
            .take(MAX_EVENT_BYTES + 1)
            .read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() as u64 <= MAX_EVENT_BYTES,
            "diagnostic event exceeds its size bound"
        );
        let payload: Value =
            serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))
                .context("invalid diagnostic dispatch event")?;
        Self::parse(platform, |name| env::var(name).ok(), &payload)
    }
}

pub(super) fn without_workflow_credentials(command: &mut Command) {
    for name in [
        "GH_TOKEN",
        "GITHUB_TOKEN",
        "ACTIONS_ID_TOKEN_REQUEST_TOKEN",
        "ACTIONS_ID_TOKEN_REQUEST_URL",
    ] {
        command.env_remove(name);
    }
}

#[derive(Default)]
pub(super) struct NativeEvidence(Mutex<Vec<Value>>);

impl NativeEvidence {
    fn push(&self, record: Value, stderr: &mut impl Write) {
        let mut rows = self.0.lock().expect("native diagnostics recorder poisoned");
        let first = record["state"] == "failed" && !rows.iter().any(|row| row["state"] == "failed");
        let notice = first.then(|| {
            json!({
                "kind":record["kind"], "gateId":record["gateId"], "role":record["role"],
                "check":record["check"], "part":record["part"], "state":record["state"],
                "exitCode":record["exitCode"]
            })
        });
        rows.push(record);
        drop(rows);
        if let Some(row) = notice {
            let line = format!("Windows first failed native check {row}\n");
            let _ = stderr.write_all(line.as_bytes());
        }
    }

    pub(super) fn command(
        &self,
        role: &str,
        check: &str,
        part: usize,
        result: &std::io::Result<ExitStatus>,
    ) {
        let (state, code) = match result {
            Ok(status) if status.success() => ("passed", status.code()),
            Ok(status) => ("failed", status.code()),
            Err(_) => ("not_started", None),
        };
        self.push(
            json!({"kind":"native_command", "role":role, "check":check, "part":part,
            "state":state, "exitCode":code}),
            &mut std::io::stderr(),
        );
    }

    pub(super) fn git_path_gate(&self, result: &Result<()>) {
        self.push(
            json!({"kind":"native_gate","gateId":"ci_windows_native_git_path",
            "state":if result.is_ok() {"passed"} else {"failed"}}),
            &mut std::io::stderr(),
        );
    }

    pub(super) fn roster(&self, role: &str, check: &str, baseline: &str, count: usize) {
        self.push(
            json!({"kind":"native_roster", "role":role, "check":check,
            "state":"exact_disjoint_complete", "fullCount":count, "exclusiveCount":1,
            "complementCount":count-1, "libtestRecords":baseline.lines().collect::<Vec<_>>() }),
            &mut std::io::stderr(),
        );
    }

    pub(super) fn verify_complete<'a>(
        &self,
        expected_commands: impl IntoIterator<Item = (&'a str, &'a str, usize)>,
        gate: &str,
        roster_role: &str,
    ) -> Result<()> {
        use std::collections::BTreeSet;
        let expected = expected_commands.into_iter().collect::<BTreeSet<_>>();
        let rows = self.0.lock().expect("native diagnostics recorder poisoned");
        let mut observed = BTreeSet::new();
        let mut gates = 0;
        let mut rosters = 0;
        for row in rows.iter() {
            match row["kind"].as_str() {
                Some("native_command") => {
                    let key = (
                        row["role"]
                            .as_str()
                            .context("diagnostic command role missing")?,
                        row["check"]
                            .as_str()
                            .context("diagnostic command identity missing")?,
                        row["part"]
                            .as_u64()
                            .context("diagnostic command part missing")?
                            .try_into()?,
                    );
                    ensure!(
                        row["state"] == "passed" && row["exitCode"] == 0 && observed.insert(key),
                        "diagnostic command failed or repeated"
                    );
                }
                Some("native_gate") if row["state"] == "passed" && row["gateId"] == gate => {
                    gates += 1
                }
                Some("native_roster")
                    if row["state"] == "exact_disjoint_complete" && row["role"] == roster_role =>
                {
                    rosters += 1
                }
                _ => anyhow::bail!("unregistered or invalid diagnostic result"),
            }
        }
        ensure!(
            !expected.is_empty()
                && observed == expected
                && gates == 1
                && rosters == usize::from(!roster_role.is_empty()),
            "incomplete native diagnostic evidence"
        );
        Ok(())
    }

    pub(super) fn phase_rows(&self) -> Vec<Value> {
        self.0
            .lock()
            .expect("native diagnostics recorder poisoned")
            .clone()
    }

    #[cfg(test)]
    pub(super) fn validated_phase_rows(
        receipt: &Value,
        context: &Context,
        scope: &[&str],
    ) -> Result<Vec<Value>> {
        ensure!(
            receipt["kind"] == "native_verification_diagnostic"
                && receipt["formalEvidence"] == false
                && receipt["diagnosticOnly"] == true
                && receipt["context"] == serde_json::to_value(context)?
                && receipt["nativeScope"] == json!(scope)
                && receipt["state"] == "passed",
            "missing or mismatched Windows native phase receipt"
        );
        Ok(receipt["results"]
            .as_array()
            .context("missing Windows native phase results")?
            .clone())
    }

    pub(super) fn from_rows(rows: Vec<Value>) -> Self {
        Self(Mutex::new(rows))
    }

    pub(super) fn render(self, context: &Context, scope: &[&str], passed: bool) -> Value {
        json!({"schemaVersion":1, "kind":"native_verification_diagnostic",
            "diagnosticOnly":true, "context":context, "nativeScope":scope,
            "state":if passed {"passed"} else {"failed"}, "formalEvidence":false,
            "results":self.0.into_inner().expect("native diagnostics recorder poisoned")})
    }
}

pub(super) fn save_win_native_component(provider_temp: &Path, result: &Value) -> Result<()> {
    const MAX_RESULT_BYTES: usize = 1024 * 1024;
    let temp = fs::canonicalize(provider_temp)?;
    let directory = temp.join("cockpit-windows-native-diagnostic");
    fs::create_dir(&directory)?;
    let payload = serde_json::to_vec(result)?;
    ensure!(
        payload.len() < MAX_RESULT_BYTES,
        "native diagnostic result exceeded its bound"
    );
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(directory.join("component.json"))?;
    file.write_all(&payload)?;
    file.write_all(b"\n")?;
    file.sync_all()?;
    Ok(())
}

pub(super) fn save_windows_phase(
    provider_temp: &Path,
    phase: &str,
    result: &Value,
) -> Result<PathBuf> {
    ensure!(
        matches!(
            phase,
            "boundaries" | "repository" | "repository-lifecycle" | "repository-remaining"
        ),
        "unregistered Windows diagnostic phase"
    );
    let temp = fs::canonicalize(provider_temp)?;
    let directory = temp.join(format!("cockpit-windows-native-diagnostic-{phase}"));
    fs::create_dir(&directory)?;
    let payload = serde_json::to_vec(result)?;
    ensure!(
        payload.len() < 1024 * 1024,
        "oversized Windows phase receipt"
    );
    let path = directory.join("component.json");
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    file.write_all(&payload)?;
    file.sync_all()?;
    Ok(path)
}

#[cfg(test)]
pub(super) fn load_windows_boundaries(provider_temp: &Path) -> Result<Value> {
    let temp = fs::canonicalize(provider_temp)?;
    let path = temp.join("cockpit-windows-native-diagnostic-boundaries/component.json");
    ensure!(
        fs::symlink_metadata(&path)?.file_type().is_file()
            && fs::canonicalize(&path)?.starts_with(&temp),
        "invalid Windows boundary evidence path"
    );
    let mut payload = Vec::new();
    File::open(path)?
        .take(1024 * 1024)
        .read_to_end(&mut payload)?;
    ensure!(
        payload.len() < 1024 * 1024,
        "oversized Windows boundary receipt"
    );
    Ok(serde_json::from_slice(&payload)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn first_failure_is_visible_before_join_and_later_rows_survive() {
        let evidence = NativeEvidence::default();
        let mut out = Vec::new();
        let pass = json!({"state":"passed"});
        let failed = json!({"kind":"native_command","role":"boundaries","part":0,
            "check":"suite","state":"failed","exitCode":101,"stderr":"private"});
        let other = json!({"state":"failed","role":"repository-library-lifecycle"});
        evidence.push(pass.clone(), &mut out);
        assert!(out.is_empty());
        evidence.push(failed.clone(), &mut out);
        let first = String::from_utf8(out.clone()).unwrap();
        let line = first
            .strip_prefix("Windows first failed native check ")
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(line).unwrap(),
            json!({
                "kind":"native_command","role":"boundaries","part":0,"check":"suite",
                "state":"failed","exitCode":101,"gateId":null
            })
        );
        evidence.push(other.clone(), &mut out);
        evidence.push(pass.clone(), &mut out);
        assert_eq!(out, first.as_bytes());
        assert_eq!(
            evidence.phase_rows(),
            vec![pass.clone(), failed, other, pass]
        );
    }

    #[test]
    fn short_writes_preserve_the_complete_first_failure_line() {
        #[derive(Default)]
        struct Short(Vec<u8>);
        impl Write for Short {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                let count = bytes.len().min(3);
                self.0.extend_from_slice(&bytes[..count]);
                Ok(count)
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let mut short = Short::default();
        let row = json!({"kind":"native_command","role":"boundaries","part":0,
            "check":"suite","state":"failed","exitCode":101});
        NativeEvidence::default().push(row.clone(), &mut short);
        let mut expected = row;
        expected["gateId"] = Value::Null;
        assert_eq!(
            short.0,
            format!("Windows first failed native check {expected}\n").as_bytes()
        );
    }

    #[test]
    fn missing_exit_and_unwritable_diagnostics_do_not_change_observations() {
        let gate = json!({"kind":"native_gate","gateId":"ci_windows_native_git_path",
            "state":"failed"});
        let evidence = NativeEvidence::default();
        let mut out = Vec::new();
        evidence.push(json!({"state":"not_started"}), &mut out);
        assert!(out.is_empty());
        evidence.push(gate.clone(), &mut out);
        assert!(
            String::from_utf8(out)
                .unwrap()
                .contains("\"exitCode\":null")
        );
        let broken = NativeEvidence::default();
        struct Closed;
        impl Write for Closed {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                unreachable!()
            }
        }
        broken.push(gate.clone(), &mut Closed);
        let mut next = Vec::new();
        broken.push(gate.clone(), &mut next);
        assert!(next.is_empty());
        assert_eq!(broken.phase_rows(), vec![gate.clone(), gate]);
    }

    #[test]
    fn phase_checkpoint_requires_complete_matching_context_and_scope() {
        let context = Context {
            mode: Mode::ReleaseTests,
            candidate_sha: "a".repeat(40),
            workflow_sha: "b".repeat(40),
            run_id: 2,
            run_attempt: 1,
            platform: "x86_64-pc-windows-msvc",
        };
        let roles = ["boundaries"];
        let receipt = NativeEvidence::default().render(&context, &roles, true);
        let temp = tempfile::tempdir().unwrap();
        save_windows_phase(temp.path(), "boundaries", &receipt).unwrap();
        assert!(save_windows_phase(temp.path(), "boundaries", &receipt).is_err());
        assert!(save_windows_phase(temp.path(), "other", &receipt).is_err());
        let persisted = load_windows_boundaries(temp.path()).unwrap();
        let rows = NativeEvidence::validated_phase_rows(&persisted, &context, &roles).unwrap();
        assert!(
            NativeEvidence::from_rows(rows)
                .verify_complete([("boundaries", "real_check", 0)], "git_gate", "")
                .is_err()
        );
        assert!(NativeEvidence::validated_phase_rows(&persisted, &context, &["other"]).is_err());
        for (field, value) in [
            ("runAttempt", json!(2)),
            ("workflowSha", json!("c".repeat(40))),
        ] {
            let mut mutated = persisted.clone();
            mutated["context"][field] = value;
            assert!(NativeEvidence::validated_phase_rows(&mutated, &context, &roles).is_err());
        }
        let mut failed = persisted;
        failed["state"] = json!("failed");
        assert!(NativeEvidence::validated_phase_rows(&failed, &context, &roles).is_err());
    }

    fn env(key: &str) -> Option<String> {
        Some(
            match key {
                "GITHUB_ACTIONS" => "true",
                "RUNNER_ENVIRONMENT" => "github-hosted",
                "GITHUB_EVENT_NAME" => "workflow_dispatch",
                "GITHUB_REF_TYPE" => "branch",
                "GITHUB_REF" => "refs/heads/candidate",
                "GITHUB_REPOSITORY_OWNER" | "GITHUB_ACTOR" | "GITHUB_TRIGGERING_ACTOR" => "owner",
                "GITHUB_REPOSITORY" => "owner/cockpit",
                "GITHUB_RUN_ID" => "123",
                "GITHUB_RUN_ATTEMPT" => "1",
                "GITHUB_SHA" | "AI_COCKPIT_VERIFICATION_CANDIDATE_SHA" => {
                    "0123456789abcdef0123456789abcdef01234567"
                }
                "GITHUB_WORKFLOW_SHA" => "89abcdef0123456789abcdef0123456789abcdef",
                "AI_COCKPIT_VERIFICATION_MODE" => "ordinary",
                _ => return None,
            }
            .to_owned(),
        )
    }
    fn payload() -> Value {
        json!({"repository":{"full_name":"owner/cockpit","owner":{"login":"owner"}},"sender":{"login":"owner"},
            "ref":"candidate","inputs":{"mode":"ordinary","candidate_sha":env("GITHUB_SHA").unwrap(),
            "native_target":"x86_64-pc-windows-msvc"}})
    }
    #[test]
    fn authentic_owner_dispatch_is_separate_and_bound_to_the_selected_native_host() {
        let parsed = Context::parse("x86_64-pc-windows-msvc", env, &payload()).unwrap();
        let json = serde_json::to_value(parsed).unwrap();
        assert_eq!(json["mode"], "ordinary");
        assert_eq!(json["platform"], "x86_64-pc-windows-msvc");
        assert_eq!(json["candidateSha"], env("GITHUB_SHA").unwrap());
        for (key, bad) in [
            ("GITHUB_EVENT_NAME", "push"),
            ("GITHUB_REF_TYPE", "tag"),
            ("RUNNER_ENVIRONMENT", "self-hosted"),
            ("GITHUB_TRIGGERING_ACTOR", "other"),
            ("GITHUB_SHA", "main"),
            (
                "AI_COCKPIT_VERIFICATION_CANDIDATE_SHA",
                "1234567890abcdef1234567890abcdef12345678",
            ),
            ("AI_COCKPIT_VERIFICATION_MODE", "arbitrary-cmd"),
        ] {
            assert!(
                Context::parse(
                    "x86_64-pc-windows-msvc",
                    |name| {
                        if key == name {
                            Some(bad.into())
                        } else {
                            env(name)
                        }
                    },
                    &payload()
                )
                .is_err(),
                "{key}"
            );
        }
        let mut release = payload();
        release["inputs"]["mode"] = json!("release_tests");
        assert!(Context::parse("x86_64-pc-windows-msvc", env, &release).is_err());
        let release_env = |key: &str| match key {
            "AI_COCKPIT_VERIFICATION_MODE" => Some("release_tests".to_owned()),
            _ => env(key),
        };
        assert!(
            Context::parse("x86_64-pc-windows-msvc", release_env, &release)
                .is_ok_and(|context| context.mode == Mode::ReleaseTests)
        );
        for (key, value) in [
            ("native_target", "x86_64-unknown-linux-gnu"),
            ("candidate_sha", "main"),
        ] {
            let mut wrong = release.clone();
            wrong["inputs"][key] = json!(value);
            assert!(Context::parse("x86_64-pc-windows-msvc", release_env, &wrong).is_err());
        }
        let mut payload = payload();
        payload["sender"]["login"] = json!("other");
        assert!(Context::parse("x86_64-pc-windows-msvc", env, &payload).is_err());
    }

    #[test]
    fn component_receipt_never_reuses_an_earlier_attempt_artifact() {
        let temp = tempfile::tempdir().unwrap();
        assert!(save_win_native_component(temp.path(), &json!({"state":"failed"})).is_ok());
        let path = temp
            .path()
            .join("cockpit-windows-native-diagnostic/component.json");
        let first = fs::read(&path).unwrap();
        assert!(save_win_native_component(temp.path(), &json!({"state":"passed"})).is_err());
        assert_eq!(fs::read(path).unwrap(), first);
    }
    #[cfg(unix)]
    #[test]
    fn incomplete_duplicate_and_untrusted_results_cannot_pass_and_report_is_not_formal() {
        use std::os::unix::process::ExitStatusExt;
        let context = Context::parse("x86_64-pc-windows-msvc", env, &payload()).unwrap();
        let recorder = NativeEvidence::default();
        let expected = [("remaining", "suite", 0), ("remaining", "suite", 1)];
        let gate = "ci_windows_native_git_path";
        let rc0 = Ok(ExitStatus::from_raw(0));
        assert!(
            recorder
                .verify_complete(expected, gate, "remaining")
                .is_err()
        );
        recorder.git_path_gate(&Ok(()));
        recorder.roster("remaining", "suite", "one: test\ntwo: test\n", 2);
        recorder.command("remaining", "suite", 0, &rc0);
        assert!(
            recorder
                .verify_complete(expected, gate, "remaining")
                .is_err()
        );
        recorder.command("remaining", "suite", 1, &rc0);
        assert!(
            recorder
                .verify_complete(expected, gate, "remaining")
                .is_ok()
        );
        recorder.command("remaining", "suite", 1, &rc0);
        assert!(
            recorder
                .verify_complete(expected, gate, "remaining")
                .is_err()
        );
        let report = recorder.render(&context, &["remaining"], false);
        assert_eq!(report["state"], "failed");
        assert_eq!(report["formalEvidence"], false);
        assert_eq!(report["diagnosticOnly"], true);
        assert!(report.get("receipt").is_none());
        let mut command = Command::new("cargo");
        command.env("GITHUB_TOKEN", "mock").env("GH_TOKEN", "mock");
        without_workflow_credentials(&mut command);
        assert!(command.get_envs().all(|(_, value)| value.is_none()));
    }
}
