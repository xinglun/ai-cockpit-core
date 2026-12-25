use super::*;
use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::{Dir, OpenOptions};
use std::time::Instant;
use std::{cell::RefCell, io::Write};

const EVIDENCE_BLOB_LIMIT: usize = 8 * 1024 * 1024;

pub(super) struct EvidenceSink {
    directory: Dir,
    stored: RefCell<BTreeSet<String>>,
}

impl EvidenceSink {
    pub(super) fn open(path: &Path, source: &Path, tool: &Path) -> Result<Self> {
        Self::open_excluding(path, source, Some(tool))
    }

    pub(super) fn open_hosted(path: &Path, source: &Path) -> Result<Self> {
        Self::open_excluding(path, source, None)
    }

    fn open_excluding(path: &Path, source: &Path, tool: Option<&Path>) -> Result<Self> {
        ensure!(
            path.is_absolute()
                && !path.starts_with(source)
                && !source.starts_with(path)
                && tool.is_none_or(|tool| !path.starts_with(tool) && !tool.starts_with(path)),
            "proof evidence directory must be separate from candidate source and verifier tools"
        );
        let parent = path.parent().context("proof evidence directory parent")?;
        let name = path.file_name().context("proof evidence directory name")?;
        ensure!(
            parent.canonicalize()? == parent,
            "proof evidence parent must be canonical"
        );
        let parent = Dir::open_ambient_dir(parent, cap_std::ambient_authority())?;
        match parent.symlink_metadata(name) {
            Ok(meta) => ensure!(
                meta.is_dir(),
                "proof evidence destination must be a regular directory"
            ),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                #[cfg(unix)]
                {
                    use cap_std::fs::DirBuilderExt;
                    let mut builder = cap_std::fs::DirBuilder::new();
                    builder.mode(0o700);
                    parent.create_dir_with(name, &builder)?;
                }
                #[cfg(not(unix))]
                parent.create_dir(name)?;
            }
            Err(error) => return Err(error.into()),
        }
        ensure!(
            path.canonicalize()? == path,
            "proof evidence destination must be canonical"
        );
        let directory = parent.open_dir_nofollow(name)?;
        ensure!(
            directory.entries()?.next().is_none(),
            "proof evidence destination must be empty and independent"
        );
        Ok(Self {
            directory,
            stored: RefCell::new(BTreeSet::new()),
        })
    }

    pub(super) fn blob(&self, bytes: &[u8]) -> Result<String> {
        ensure!(
            bytes.len() <= EVIDENCE_BLOB_LIMIT,
            "proof evidence blob exceeds capture bound"
        );
        let name = format!("{:x}", Sha256::digest(bytes));
        if !self.stored.borrow().contains(&name) {
            let mut options = OpenOptions::new();
            options
                .write(true)
                .create_new(true)
                .follow(FollowSymlinks::No);
            #[cfg(unix)]
            {
                use cap_std::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut file = self.directory.open_with(&name, &options)?;
            file.write_all(bytes)?;
            file.sync_all()?;
            self.stored.borrow_mut().insert(name.clone());
        }
        Ok(format!("sha256:{name}"))
    }

    pub(super) fn json(&self, value: &Value) -> Result<String> {
        self.blob(&serde_json::to_vec(value)?)
    }

    pub(super) fn hosted_phase(
        &self,
        root: &str,
        phase: &str,
        binding: &str,
        root_digest: &str,
        event: &Event<'_>,
    ) -> Result<String> {
        let mut row = evidence(root, phase, event);
        row["kind"] = json!("hosted_registered_proof_phase");
        row["schemaVersion"] = json!(1);
        row["sourceBindingSha256"] = json!(binding);
        row["rootSha256"] = json!(root_digest);
        if let Event::Out { output, .. } = event {
            row["stdoutSha256"] = json!(output.map(|raw| self.blob(&raw.stdout)).transpose()?);
            row["stderrSha256"] = json!(output.map(|raw| self.blob(&raw.stderr)).transpose()?);
        }
        self.json(&row)
    }
}

#[derive(Debug)]
pub(super) enum Event<'a> {
    In,
    Out {
        elapsed_ms: u128,
        result_class: &'static str,
        output: Option<&'a Output>,
        direct_reaped: Option<bool>,
    },
}

fn validation_class(error: &anyhow::Error) -> &'static str {
    if error.downcast_ref::<serde_json::Error>().is_some() {
        return "verifier_json_invalid";
    }
    let detail = error.to_string();
    if detail.starts_with("wrong Verus version") {
        "verifier_identity_mismatch"
    } else if detail.starts_with("missing exact governance proof") {
        "proof_result_incomplete"
    } else if detail.starts_with("the deliberate contradiction") {
        "expected_assertion_not_proven_rejected"
    } else if detail.starts_with("missing exact positive governance theorem") {
        "positive_theorem_missing"
    } else {
        "proof_verdict_refused"
    }
}

pub(super) fn run_phase<T>(
    name: &'static str,
    capture_phase: impl FnOnce() -> Result<Output>,
    validate_phase: impl FnOnce(&Output) -> Result<T>,
    observe: &impl Fn(&'static str, Event<'_>),
) -> Result<T> {
    observe(name, Event::In);
    let started = Instant::now();
    match capture_phase() {
        Ok(output) => {
            let result = validate_phase(&output);
            observe(
                name,
                Event::Out {
                    elapsed_ms: started.elapsed().as_millis(),
                    result_class: result.as_ref().err().map_or("observed", validation_class),
                    output: Some(&output),
                    direct_reaped: None,
                },
            );
            result
        }
        Err(error) => {
            let failure = error.downcast_ref::<bounded_child::ChildFailure>();
            observe(
                name,
                Event::Out {
                    elapsed_ms: started.elapsed().as_millis(),
                    result_class: failure
                        .map_or("phase_spawn_or_capture_failed", |failure| failure.reason),
                    direct_reaped: failure.and_then(|failure| failure.direct_reaped),
                    output: None,
                },
            );
            Err(error)
        }
    }
}

pub(super) fn write(root: &str, phase: &str, event: Event<'_>) {
    let line = evidence(root, phase, &event);
    let _ = writeln!(io::stderr().lock(), "registered_proof_phase {line}");
}

fn evidence(root: &str, phase: &str, event: &Event<'_>) -> Value {
    match event {
        Event::In => json!({"root": root, "phase": phase, "event": "IN"}),
        Event::Out {
            elapsed_ms,
            result_class,
            output,
            direct_reaped,
        } => {
            #[cfg(unix)]
            use std::os::unix::process::ExitStatusExt;
            #[cfg(unix)]
            let signal = output.and_then(|output| output.status.signal());
            #[cfg(not(unix))]
            let signal = Option::<i32>::None;
            json!({
                "root": root, "phase": phase, "event": "OUT", "elapsedMs": elapsed_ms,
                "resultClass": result_class,
                "exit": output.and_then(|output| output.status.code()), "signal": signal,
                "stdoutBytes": output.map(|output| output.stdout.len()),
                "stderrBytes": output.map(|output| output.stderr.len()),
                "directReaped": direct_reaped,
            })
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::os::unix::process::ExitStatusExt;

    #[test]
    fn real_diagnostic_events_pair_and_do_not_disclose_verifier_output() {
        let rows = RefCell::new(Vec::new());
        let result: Result<()> = run_phase(
            "negativeMalformedCleanupDraft",
            || {
                Ok(Output {
                    status: std::process::ExitStatus::from_raw(1 << 8),
                    stdout: b"verifier stdout is not evidence text".to_vec(),
                    stderr: b"verifier stderr is not evidence text".to_vec(),
                })
            },
            |_| bail!("the deliberate contradiction arbitrary rejected detail"),
            &|phase, event| {
                rows.borrow_mut()
                    .push(evidence("ordinaryCleanupApplyBinding", phase, &event))
            },
        );
        assert!(
            result
                .unwrap_err()
                .to_string()
                .contains("arbitrary rejected detail")
        );
        let lines = rows.into_inner();
        assert_eq!(lines[0]["event"], "IN");
        assert_eq!(lines[1]["event"], "OUT");
        assert_eq!(lines[1]["root"], "ordinaryCleanupApplyBinding");
        assert_eq!(lines[1]["phase"], "negativeMalformedCleanupDraft");
        assert_eq!(lines[1]["exit"], 1);
        assert_eq!(
            lines[1]["resultClass"],
            "expected_assertion_not_proven_rejected"
        );
        assert!(!lines[1].to_string().contains("verifier stderr"));
        assert!(!lines[1].to_string().contains("arbitrary rejected detail"));
    }

    #[test]
    fn hosted_capture_preserves_exact_raw_bytes_on_rejected_phase() {
        let temp = tempfile::tempdir().unwrap();
        let parent = temp.path().canonicalize().unwrap();
        let source = parent.join("source");
        fs::create_dir(&source).unwrap();
        let destination = parent.join("raw");
        let sink = EvidenceSink::open_hosted(&destination, &source).unwrap();
        let binding = sink
            .json(&json!({"testedRevision":"exact candidate", "run":"42", "attempt":"2"}))
            .unwrap();
        let rows = RefCell::new(Vec::new());
        let result: Result<()> = run_phase(
            "positive",
            || {
                Ok(Output {
                    status: std::process::ExitStatus::from_raw(1 << 8),
                    stdout: b"actual observed stdout".to_vec(),
                    stderr: b"actual observed stderr".to_vec(),
                })
            },
            |_| bail!("expected failure remains failure"),
            &|phase, event| {
                rows.borrow_mut().push(
                    sink.hosted_phase("proof.rs", phase, &binding, "root digest", &event)
                        .unwrap(),
                );
            },
        );
        assert!(result.is_err());
        let read = |digest: &str| {
            fs::read(destination.join(digest.strip_prefix("sha256:").unwrap())).unwrap()
        };
        let rows = rows.into_inner();
        assert_eq!(rows.len(), 2);
        let input: Value = serde_json::from_slice(&read(&rows[0])).unwrap();
        let output: Value = serde_json::from_slice(&read(&rows[1])).unwrap();
        assert_eq!(input["event"], "IN");
        assert_eq!(output["event"], "OUT");
        assert_eq!(output["exit"], 1);
        assert_eq!(output["resultClass"], "proof_verdict_refused");
        assert_eq!(output["sourceBindingSha256"], binding);
        assert_eq!(output["rootSha256"], "root digest");
        assert_eq!(
            read(output["stdoutSha256"].as_str().unwrap()),
            b"actual observed stdout"
        );
        assert_eq!(
            read(output["stderrSha256"].as_str().unwrap()),
            b"actual observed stderr"
        );
        assert!(EvidenceSink::open_hosted(&destination, &source).is_err());
    }

    #[test]
    fn capture_deadline_pairs_and_does_not_run_result_validation() {
        let rows = RefCell::new(Vec::new());
        let result = run_phase(
            "positive",
            || {
                Err(bounded_child::ChildFailure {
                    operation: "arbitrary process output".into(),
                    reason: "phase_deadline",
                    direct_reaped: Some(true),
                }
                .into())
            },
            |_| -> Result<()> { panic!("no captured result") },
            &|phase, event| {
                rows.borrow_mut()
                    .push(evidence("ordinaryCleanupApplyBinding", phase, &event))
            },
        );
        assert!(result.is_err());
        let lines = rows.into_inner();
        assert_eq!(lines[0]["event"], "IN");
        assert_eq!(lines[1]["event"], "OUT");
        assert_eq!(lines[1]["resultClass"], "phase_deadline");
        assert_eq!(lines[1]["directReaped"], true);
        assert!(lines[1]["exit"].is_null());
        assert!(!lines[1].to_string().contains("arbitrary process output"));
    }
}
