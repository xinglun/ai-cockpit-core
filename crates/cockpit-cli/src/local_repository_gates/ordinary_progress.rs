#[cfg(target_os = "linux")]
use std::{fs::File, os::unix::fs::FileExt, time::Instant};

const PREFIX: &str = "COCKPIT_ORDINARY_PROGRESS:";

#[cfg(target_os = "linux")]
pub(super) fn emit<T>(nonce: &str, gate: &str, deadline: Instant, run: impl FnOnce() -> T) -> T {
    let started = Instant::now();
    let remaining = deadline.saturating_duration_since(started).as_millis();
    eprintln!("{PREFIX}{nonce}:{gate}:start:{remaining}");
    let result = run();
    eprintln!(
        "{PREFIX}{nonce}:{gate}:end:{}",
        started.elapsed().as_millis()
    );
    result
}

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Sample<'a> {
    gate_id: &'a str,
    remaining_ms_at_start: u64,
    ended_elapsed_ms: Option<u64>,
}

#[cfg(target_os = "linux")]
pub(super) fn read<'a>(
    channel: &File,
    nonce: &str,
    gates: &[&'a str],
    max_elapsed_ms: u128,
    max_channel_bytes: u64,
) -> Option<Vec<Sample<'a>>> {
    let size = channel.metadata().ok()?.len();
    if size > max_channel_bytes {
        return None;
    }
    let mut bytes = vec![0; usize::try_from(size).ok()?];
    channel.read_exact_at(&mut bytes, 0).ok()?;
    read_lines(
        &String::from_utf8_lossy(&bytes),
        nonce,
        gates,
        max_elapsed_ms,
    )
}

fn read_lines<'a>(
    text: &str,
    nonce: &str,
    gates: &[&'a str],
    max_elapsed_ms: u128,
) -> Option<Vec<Sample<'a>>> {
    let positions: std::collections::BTreeMap<_, _> = gates
        .iter()
        .copied()
        .enumerate()
        .map(|(index, gate)| (gate, index))
        .collect();
    let mut samples = Vec::<Sample>::new();
    let mut previous = None;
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
        let (&gate, &index) = positions.get_key_value(gate)?;
        let (edge, value) = event.split_once(':')?;
        let elapsed = value
            .parse::<u64>()
            .ok()
            .filter(|ms| u128::from(*ms) <= max_elapsed_ms)?;
        match edge {
            "start" => {
                if previous.is_some_and(|last| last >= index)
                    || samples.last().is_some_and(|last| {
                        last.ended_elapsed_ms.is_none() || last.remaining_ms_at_start < elapsed
                    })
                {
                    return None;
                }
                previous = Some(index);
                samples.push(Sample {
                    gate_id: gate,
                    remaining_ms_at_start: elapsed,
                    ended_elapsed_ms: None,
                });
            }
            "end" => {
                let last = samples.last_mut()?;
                if last.gate_id != gate || last.ended_elapsed_ms.is_some() {
                    return None;
                }
                last.ended_elapsed_ms = Some(elapsed);
            }
            _ => return None,
        }
    }
    Some(samples)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cutoff_reads_start_with_remaining_budget() {
        let journal = format!(
            "{PREFIX}nonce:first:start:450
{PREFIX}nonce:first:end:20
{PREFIX}nonce:second:start:150
"
        );
        assert_eq!(
            read_lines(&journal, "nonce", &["first", "second"], 500),
            Some(vec![
                Sample {
                    gate_id: "first",
                    remaining_ms_at_start: 450,
                    ended_elapsed_ms: Some(20)
                },
                Sample {
                    gate_id: "second",
                    remaining_ms_at_start: 150,
                    ended_elapsed_ms: None
                },
            ])
        );
    }

    #[test]
    fn cutoff_samples_only_complete_lines_bound_to_its_lane_and_nonce() {
        let lines = format!(
            "fixture stdout
{PREFIX}other:approved:start:400
{PREFIX}nonce:approved:start:450
{PREFIX}nonce:approved:end:321
{PREFIX}nonce:unfinished:start:100
{PREFIX}nonce:unfinished:end:2"
        );
        let roster = &["approved", "unfinished"];
        let samples = read_lines(&lines, "nonce", roster, 500).unwrap();
        assert_eq!(samples.len(), 2);
        assert_eq!(samples[1].ended_elapsed_ms, None);
        assert_eq!(read_lines(&lines, "nonce", &["approved"], 500), None);
        assert_eq!(read_lines(&lines, "missing", roster, 500), Some(vec![]));
        for malformed in [
            format!(
                "{PREFIX}nonce:approved:start:501
"
            ),
            format!(
                "{PREFIX}nonce:approved:end:1
"
            ),
            format!(
                "{PREFIX}nonce:approved:start:400
{PREFIX}nonce:approved:start:10
"
            ),
            format!(
                "{PREFIX}nonce:unfinished:start:250
{PREFIX}nonce:unfinished:end:5
{PREFIX}nonce:approved:start:200
"
            ),
        ] {
            assert_eq!(read_lines(&malformed, "nonce", roster, 500), None);
        }
    }

    #[test]
    fn journal_preserves_all_admitted_gates_even_with_unrelated_output() {
        use std::fmt::Write;
        let ids: Vec<_> = (0..360).map(|index| format!("gate_{index}")).collect();
        let roster: Vec<_> = ids.iter().map(String::as_str).collect();
        let mut text = String::new();
        for (index, gate) in roster.iter().enumerate() {
            writeln!(
                text,
                "{PREFIX}nonce:{gate}:start:{}
{PREFIX}nonce:{gate}:end:1",
                1000 - index
            )
            .unwrap();
            writeln!(text, "{}", "unrelated private stderr ".repeat(12)).unwrap();
        }
        assert!(text.len() > 128 * 1024);
        let samples = read_lines(&text, "nonce", &roster, 1000).unwrap();
        assert_eq!(samples.len(), roster.len());
        assert_eq!(samples[0].gate_id, roster[0]);
        assert_eq!(samples[359].gate_id, roster[359]);
    }
}
