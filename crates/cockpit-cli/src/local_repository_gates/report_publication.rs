use cockpit_agent::{DirectProbeChild, run_bounded_prepared_input};
use serde_json::Value;
use std::io::{self, Seek, Write};
use std::process::{Command, Output};
use std::time::{Duration, Instant};

mod report_publication_rule;
use report_publication_rule::classify_report_publication;

const REPORT_STREAM_LIMIT: usize = 256 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PublicationState {
    Complete,
    NotStarted,
    Unknown,
}

#[derive(Debug)]
pub(super) struct PublicationFailure {
    state: PublicationState,
    detail: String,
}

impl PublicationFailure {
    fn new(state: PublicationState, detail: impl Into<String>) -> Self {
        Self {
            state,
            detail: detail.into(),
        }
    }

    pub(super) fn state(&self) -> &'static str {
        match self.state {
            PublicationState::NotStarted => "report_publication_not_started",
            PublicationState::Unknown => "report_publication_unknown",
            PublicationState::Complete => unreachable!("successful report has no error"),
        }
    }
}

impl std::fmt::Display for PublicationFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "{}: {}; inspect the bound gate report and receipt before proceeding; do not automatically reissue this publication",
            self.state(),
            self.detail
        )
    }
}

impl std::error::Error for PublicationFailure {}

struct LimitedInput<W> {
    writer: W,
    remaining: u64,
}

impl<W: Write> Write for LimitedInput<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() as u64 > self.remaining {
            return Err(io::Error::other(
                "repository gate report request exceeds its size limit",
            ));
        }
        let written = self.writer.write(bytes)?;
        self.remaining -= written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.writer.flush()
    }
}

fn publication_state(
    observation: Result<std::process::ExitStatus, DirectProbeChild>,
) -> PublicationState {
    classify_report_publication!(
        observation,
        DirectProbeChild::NotSpawned,
        |status: std::process::ExitStatus| status.success()
    )
}

pub(super) fn publish_report(
    command: Command,
    request: &Value,
    remaining: Duration,
) -> Result<Output, PublicationFailure> {
    let started = Instant::now();
    let not_started = |error: &dyn std::error::Error| {
        PublicationFailure::new(PublicationState::NotStarted, error.to_string())
    };
    if remaining.is_zero() {
        return Err(PublicationFailure::new(
            PublicationState::NotStarted,
            "report deadline expired before submission",
        ));
    }
    let mut input = tempfile::tempfile().map_err(|error| not_started(&error))?;
    serde_json::to_writer(
        LimitedInput {
            writer: &mut input,
            remaining: crate::repository_gate_report::MAX_REQUEST_BYTES,
        },
        request,
    )
    .map_err(|error| not_started(&error))?;
    input.rewind().map_err(|error| not_started(&error))?;
    match run_bounded_prepared_input(
        command,
        input,
        remaining.saturating_sub(started.elapsed()),
        REPORT_STREAM_LIMIT,
        REPORT_STREAM_LIMIT,
    ) {
        Ok(output) => {
            let state = publication_state(Ok(output.status));
            if state == PublicationState::Complete {
                Ok(output)
            } else {
                Err(PublicationFailure::new(
                    state,
                    format!(
                        "report writer exited {}: {}",
                        output.status,
                        String::from_utf8_lossy(&output.stderr)
                    ),
                ))
            }
        }
        Err(error) => Err(PublicationFailure::new(
            publication_state(Err(error.direct_child)),
            error.to_string(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    #[ignore = "isolated benign report writer process helper"]
    fn report_writer_helper() {
        let mut request = String::new();
        io::stdin().read_to_string(&mut request).unwrap();
        let request: Value = serde_json::from_str(&request).unwrap();
        let path = request["fixturePath"].as_str().unwrap();
        let marker = request["marker"].as_str().unwrap();
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap()
            .write_all(marker.as_bytes())
            .unwrap();
        if request["fail"] == true {
            std::process::exit(9);
        }
        if request["stall"] == true {
            std::thread::sleep(Duration::from_secs(12));
        }
    }

    #[test]
    fn lost_report_writer_result_is_bounded_and_never_reissued() {
        let fixture = tempfile::tempdir().expect("isolated gate report directory");
        let evidence = fixture.path().join("fixture-report-effects");
        let command = || {
            let mut command = Command::new(std::env::current_exe().unwrap());
            command.args([
                "--exact",
                "local_repository_gates::report_publication::tests::report_writer_helper",
                "--ignored",
            ]);
            command
        };
        let request = |marker: &str, stall: bool| serde_json::json!({"fixturePath": evidence, "marker": marker, "stall": stall});
        publish_report(command(), &request("known;", false), Duration::from_secs(3)).unwrap();
        let started = Instant::now();
        let unknown = publish_report(
            command(),
            &request("one-attempt;", true),
            Duration::from_millis(900),
        )
        .unwrap_err();
        assert_eq!(unknown.state(), "report_publication_unknown");
        assert!(unknown.to_string().contains("do not automatically reissue"));
        assert!(started.elapsed() < Duration::from_secs(6));
        assert_eq!(std::fs::read(&evidence).unwrap(), b"known;one-attempt;");
        let absent =
            publish_report(command(), &request("never;", false), Duration::ZERO).unwrap_err();
        assert_eq!(absent.state(), "report_publication_not_started");
        assert_eq!(std::fs::read(&evidence).unwrap(), b"known;one-attempt;");
    }

    #[test]
    fn unsuccessful_reaped_writer_and_missing_spawn_are_distinct() {
        let fixture = tempfile::tempdir().unwrap();
        let evidence = fixture.path().join("fixture-report-effects");
        let request =
            serde_json::json!({"fixturePath": evidence, "marker": "failed-once;", "fail": true});
        let never = Command::new(fixture.path().join("missing-writer"));
        assert_eq!(
            publish_report(never, &request, Duration::from_secs(3))
                .unwrap_err()
                .state(),
            "report_publication_not_started"
        );
        assert!(!evidence.exists());

        let mut command = Command::new(std::env::current_exe().unwrap());
        command.args([
            "--exact",
            "local_repository_gates::report_publication::tests::report_writer_helper",
            "--ignored",
        ]);
        assert_eq!(
            publish_report(command, &request, Duration::from_secs(3))
                .unwrap_err()
                .state(),
            "report_publication_unknown"
        );
        assert_eq!(std::fs::read(evidence).unwrap(), b"failed-once;");
        assert_eq!(
            publication_state(Err(DirectProbeChild::Reaped)),
            PublicationState::Unknown
        );
        assert_eq!(
            publication_state(Err(DirectProbeChild::Unknown)),
            PublicationState::Unknown
        );
    }

    #[test]
    fn report_input_limit_does_not_change_the_admitted_prefix() {
        let mut input = LimitedInput {
            writer: Vec::new(),
            remaining: 3,
        };
        input.write_all(b"ab").unwrap();
        assert!(input.write_all(b"cd").is_err());
        assert_eq!(input.writer, b"ab");
    }
}
