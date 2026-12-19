use super::{Phase, WorkspaceTrace, group_valid};
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    fs::OpenOptions,
    io::{self, Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
    time::Instant,
};

const FILE: &str = "workspace-scheduler-admission.json";
const CAP: u64 = 65_536;
const TAIL: usize = 128;
const WORKERS: usize = 3;
const MAX_GROUP: usize = super::GROUP_CAP;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Decision {
    Admitted,
    OrderedDrain,
    ResourceBlocked,
    NoReady,
    CleanupUncertain,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Candidate {
    group: [u8; MAX_GROUP],
    len: usize,
    weight: u8,
}

impl Candidate {
    fn new(group: &str, weight: usize) -> Option<Self> {
        if !group_valid(group, Phase::Dispatch) || !(1..=WORKERS).contains(&weight) {
            return None;
        }
        let mut fixed = [0; MAX_GROUP];
        fixed[..group.len()].copy_from_slice(group.as_bytes());
        Some(Self {
            group: fixed,
            len: group.len(),
            weight: weight as u8,
        })
    }

    fn group(&self) -> String {
        String::from_utf8_lossy(&self.group[..self.len]).into_owned()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Sample {
    decision: Decision,
    candidate: Option<Candidate>,
    reserved: u8,
    available: u8,
}

#[derive(Clone, Copy)]
struct Record {
    ordinal: u64,
    call: u64,
    worker: u8,
    elapsed_ms: u64,
    sample: Sample,
}

pub(crate) struct SchedulerTrace {
    started: Instant,
    deadline: Option<Instant>,
    latest_before_deadline: Option<Record>,
    budget: u8,
    tails: VecDeque<Record>,
    last: [Option<Sample>; WORKERS],
    calls: [u64; WORKERS],
    suppressed: u64,
    dropped: u64,
    unobserved: u64,
}

impl SchedulerTrace {
    pub(crate) fn new(budget: usize, started: Instant, deadline: Option<Instant>) -> Option<Self> {
        (1..=WORKERS).contains(&budget).then(|| Self {
            started,
            deadline,
            latest_before_deadline: None,
            budget: budget as u8,
            tails: VecDeque::with_capacity(TAIL),
            last: [None; WORKERS],
            calls: [0; WORKERS],
            suppressed: 0,
            dropped: 0,
            unobserved: 0,
        })
    }

    pub(crate) fn record(
        &mut self,
        worker: usize,
        decision: Decision,
        reserved: usize,
        candidate: Option<(&str, usize)>,
    ) {
        if worker >= WORKERS || reserved > usize::from(self.budget) {
            self.unobserved = self.unobserved.saturating_add(1);
            return;
        }
        self.calls[worker] = self.calls[worker].saturating_add(1);
        let candidate = match candidate {
            Some((group, weight)) => match Candidate::new(group, weight) {
                Some(candidate) if candidate.weight <= self.budget => Some(candidate),
                _ => {
                    self.unobserved = self.unobserved.saturating_add(1);
                    return;
                }
            },
            None => None,
        };
        let sample = Sample {
            decision,
            candidate,
            reserved: reserved as u8,
            available: self.budget - reserved as u8,
        };
        if self.last[worker] == Some(sample) {
            self.suppressed = self.suppressed.saturating_add(1);
            return;
        }
        self.last[worker] = Some(sample);
        if self.tails.len() == TAIL {
            self.tails.pop_front();
            self.dropped = self.dropped.saturating_add(1);
        }
        let now = Instant::now();
        let record = Record {
            ordinal: self
                .dropped
                .saturating_add(self.tails.len() as u64)
                .saturating_add(1),
            call: self.calls[worker],
            worker: worker as u8,
            elapsed_ms: now
                .saturating_duration_since(self.started)
                .as_millis()
                .min(u64::MAX as u128) as u64,
            sample,
        };
        if self.deadline.is_some_and(|deadline| now < deadline) {
            self.latest_before_deadline = Some(record);
        }
        self.tails.push_back(record);
    }

    pub(crate) fn into_report(self) -> Report {
        Report {
            budget: self.budget,
            calls: self.calls,
            suppressed: self.suppressed,
            dropped: self.dropped,
            unobserved: self.unobserved,
            latest_before_deadline: self.latest_before_deadline.map(Event::from),
            owner_cutoff_ms: self
                .deadline
                .filter(|deadline| Instant::now() >= *deadline)
                .map(|deadline| {
                    deadline
                        .saturating_duration_since(self.started)
                        .as_millis()
                        .min(u64::MAX as u128) as u64
                }),
            events: self.tails.into_iter().map(Event::from).collect(),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct Report {
    budget: u8,
    calls: [u64; WORKERS],
    pub(crate) suppressed: u64,
    pub(crate) dropped: u64,
    unobserved: u64,
    latest_before_deadline: Option<Event>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) owner_cutoff_ms: Option<u64>,
    pub(crate) events: Vec<Event>,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct Event {
    ordinal: u64,
    pub(crate) worker: u8,
    pub(crate) call: u64,
    elapsed_ms: u64,
    pub(crate) decision: Decision,
    pub(crate) group: Option<String>,
    pub(crate) weight: Option<u8>,
    pub(crate) reserved: u8,
    pub(crate) available: u8,
}

impl From<Record> for Event {
    fn from(record: Record) -> Self {
        Self {
            ordinal: record.ordinal,
            worker: record.worker,
            call: record.call,
            elapsed_ms: record.elapsed_ms,
            decision: record.sample.decision,
            group: record.sample.candidate.map(|candidate| candidate.group()),
            weight: record.sample.candidate.map(|candidate| candidate.weight),
            reserved: record.sample.reserved,
            available: record.sample.available,
        }
    }
}

impl Report {
    fn valid(&self) -> bool {
        if !(1..=WORKERS as u8).contains(&self.budget)
            || self.events.is_empty()
            || self.events.len() > TAIL
            || self.unobserved != 0
            || self.owner_cutoff_ms.is_some_and(|cutoff| {
                cutoff > 4_800_000
                    || self
                        .latest_before_deadline
                        .as_ref()
                        .is_some_and(|event| event.elapsed_ms > cutoff)
            })
            || self.calls.into_iter().try_fold(0u64, u64::checked_add)
                != (self.events.len() as u64)
                    .checked_add(self.suppressed)
                    .and_then(|count| count.checked_add(self.dropped))
        {
            return false;
        }
        let mut calls = [0; WORKERS];
        let mut elapsed = 0;
        let mut ordinal = self.dropped;
        for event in &self.events {
            let worker = usize::from(event.worker);
            if !self.event_valid(event)
                || event.call <= calls[worker]
                || event.elapsed_ms < elapsed
                || ordinal.checked_add(1) != Some(event.ordinal)
            {
                return false;
            }
            calls[worker] = event.call;
            elapsed = event.elapsed_ms;
            ordinal = event.ordinal;
        }
        if let Some(event) = &self.latest_before_deadline {
            let Some(first) = self.events.first() else {
                return false;
            };
            if !self.event_valid(event) || event.ordinal == 0 || event.ordinal > ordinal {
                return false;
            }
            if event.ordinal <= self.dropped {
                if event.elapsed_ms > first.elapsed_ms {
                    return false;
                }
            } else if !self.events.contains(event) {
                return false;
            }
        }
        true
    }

    fn event_valid(&self, event: &Event) -> bool {
        let worker = usize::from(event.worker);
        if worker >= WORKERS
            || event.call == 0
            || event.call > self.calls[worker]
            || event.elapsed_ms > 4_800_000
            || event.reserved.checked_add(event.available) != Some(self.budget)
        {
            return false;
        }
        let candidate = match (event.group.as_deref(), event.weight) {
            (Some(group), Some(weight))
                if group_valid(group, Phase::Dispatch) && (1..=self.budget).contains(&weight) =>
            {
                Some(weight)
            }
            (None, None) => None,
            _ => return false,
        };
        match event.decision {
            Decision::Admitted => candidate.is_some_and(|weight| weight <= event.reserved),
            Decision::OrderedDrain => candidate == Some(self.budget) && event.reserved > 0,
            Decision::ResourceBlocked => candidate.is_some_and(|weight| weight > event.available),
            Decision::NoReady | Decision::CleanupUncertain => candidate.is_none(),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Document {
    schema_version: u8,
    revision: String,
    invocation: String,
    report: Report,
}

pub(crate) fn publish(trace: &WorkspaceTrace, scheduler: SchedulerTrace) -> io::Result<()> {
    let ledger = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(&trace.path)?;
    let meta = ledger.metadata()?;
    if !meta.is_file()
        || meta.nlink() != 1
        || meta.dev() != trace.device
        || meta.ino() != trace.inode
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let report = scheduler.into_report();
    if !report.valid() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let bytes = serde_json::to_vec(&Document {
        schema_version: 1,
        revision: trace.revision.clone(),
        invocation: trace.invocation.clone(),
        report,
    })?;
    if bytes.len() as u64 > CAP {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let path = trace.path.with_file_name(FILE);
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?
        .write_all(&bytes)
}

pub(crate) fn read(scratch: &Path, revision: &str, invocation: &str) -> io::Result<Report> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(scratch.join(FILE))?;
    let before = file.metadata()?;
    if !before.is_file() || before.nlink() != 1 || before.len() == 0 || before.len() > CAP {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = Vec::new();
    (&file).take(CAP + 1).read_to_end(&mut bytes)?;
    let after = file.metadata()?;
    if bytes.len() as u64 != before.len()
        || before.modified()? != after.modified()?
        || before.len() != after.len()
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let document: Document = serde_json::from_slice(&bytes)?;
    if document.schema_version != 1
        || document.revision != revision
        || document.invocation != invocation
        || !document.report.valid()
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(document.report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn latest_pre_cutoff_survives_bounded_tail_overflow() {
        let now = Instant::now();
        let mut trace = SchedulerTrace::new(3, now, Some(now + Duration::from_secs(5))).unwrap();
        trace.record(1, Decision::OrderedDrain, 1, Some(("a/test/group", 3)));
        trace.deadline = Some(Instant::now());
        for index in 0..TAIL + 8 {
            let decision = if index % 2 == 0 {
                Decision::NoReady
            } else {
                Decision::CleanupUncertain
            };
            trace.record(1, decision, 0, None);
        }
        let mut report = trace.into_report();
        assert!(report.valid());
        assert_eq!(report.dropped, 9);
        assert_eq!(report.events.len(), TAIL);
        assert_eq!(report.events.first().unwrap().ordinal, 10);
        let decision = report.latest_before_deadline.as_ref().unwrap();
        assert_eq!(decision.ordinal, 1);
        assert_eq!(decision.decision, Decision::OrderedDrain);
        assert_eq!(decision.reserved, 1);
        report.events[0].available = 2;
        assert!(!report.valid());
    }
}
