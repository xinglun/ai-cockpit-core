#[cfg(target_os = "linux")]
use std::{fs::File, os::unix::fs::FileExt};

const PREFIX: &str = "COCKPIT_ORDINARY_PROGRESS:";
#[cfg(target_os = "linux")]
const TAIL_LIMIT: u64 = 16 * 1024;

#[cfg(target_os = "linux")]
pub(super) fn emit<T>(nonce: &str, gate: &str, run: impl FnOnce() -> T) -> T {
    let started = std::time::Instant::now();
    eprintln!("{PREFIX}{nonce}:{gate}:start");
    let result = run();
    eprintln!(
        "{PREFIX}{nonce}:{gate}:end:{}",
        started.elapsed().as_millis()
    );
    result
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Sample<'a> {
    pub(super) gate: &'a str,
    pub(super) ended_elapsed_ms: Option<u64>,
}

#[cfg(target_os = "linux")]
pub(super) fn read<'a>(
    channel: &File,
    nonce: &str,
    gates: &[&'a str],
    max_elapsed_ms: u128,
) -> Option<Sample<'a>> {
    let size = channel.metadata().ok()?.len();
    let offset = size.saturating_sub(TAIL_LIMIT);
    let mut bytes = vec![0; usize::try_from(size - offset).ok()?];
    channel.read_exact_at(&mut bytes, offset).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let aligned = if offset == 0 {
        &text
    } else {
        text.split_once('\n')?.1
    };
    read_lines(aligned, nonce, gates, max_elapsed_ms)
}

fn read_lines<'a>(
    text: &str,
    nonce: &str,
    gates: &[&'a str],
    max_elapsed_ms: u128,
) -> Option<Sample<'a>> {
    let mut sample = None;
    for line in text.split_inclusive('\n') {
        let Some(line) = line.strip_suffix('\n') else {
            break;
        };
        let Some((candidate, data)) = line.strip_prefix(PREFIX).and_then(|s| s.split_once(':'))
        else {
            continue;
        };
        if candidate != nonce {
            continue;
        }
        let (gate, event) = data.split_once(':')?;
        let gate = gates.iter().copied().find(|entry| *entry == gate)?;
        if event == "start" {
            sample = Some(Sample {
                gate,
                ended_elapsed_ms: None,
            });
        } else {
            let value = event.strip_prefix("end:")?;
            let elapsed = value
                .parse::<u64>()
                .ok()
                .filter(|ms| u128::from(*ms) <= max_elapsed_ms)?;
            if sample.as_ref().is_some_and(|start| start.gate == gate) {
                sample = Some(Sample {
                    gate,
                    ended_elapsed_ms: Some(elapsed),
                });
            }
        }
    }
    sample
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cutoff_samples_only_complete_lines_bound_to_its_lane_and_nonce() {
        let lines = format!(
            "fixture stdout\n{PREFIX}other:approved:start\n{PREFIX}nonce:approved:start\n{PREFIX}nonce:approved:end:321\n{PREFIX}nonce:unfinished:start\n{PREFIX}nonce:unfinished:end:2"
        );
        assert_eq!(
            read_lines(&lines, "nonce", &["approved", "unfinished"], 500),
            Some(Sample {
                gate: "unfinished",
                ended_elapsed_ms: None
            })
        );
        assert_eq!(read_lines(&lines, "nonce", &["approved"], 500), None);
        assert_eq!(read_lines(&lines, "missing", &["approved"], 500), None);
        assert_eq!(
            read_lines(
                &format!("{PREFIX}nonce:approved:start\n{PREFIX}nonce:approved:end:999999999\n"),
                "nonce",
                &["approved"],
                500,
            ),
            None
        );
        assert_eq!(
            read_lines(
                &format!("{PREFIX}nonce:approved:end:1\n"),
                "nonce",
                &["approved"],
                500,
            ),
            None
        );
    }
}
