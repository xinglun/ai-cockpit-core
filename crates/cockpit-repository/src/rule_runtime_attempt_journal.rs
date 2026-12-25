use crate::governance::rule_publication::ordinary_git::confirmed_receipt::ConfirmedRuleReceipt;
use crate::governance::rule_publication::{AttemptClaim, runtime_port::RuleAttemptJournalPort};
use crate::{
    ObserverError, evidence_store::write_cap_immutable,
    legacy_closeout_source::read_regular_cap_bounded,
};
use cap_std::fs::Dir;
use cockpit_core::Digest;
use std::{io::ErrorKind, path::Path};

pub struct RuntimeRuleAttemptJournal<'a> {
    attempts: &'a Dir,
    display: &'a Path,
}

impl RuntimeRuleAttemptJournal<'_> {
    pub(crate) fn is_exactly_claimed(&self, operation: &Digest) -> Option<bool> {
        self.is_claimed(operation)
    }

    pub(crate) fn retain_confirmed(&self, receipt: &ConfirmedRuleReceipt<'_>) -> bool {
        const LIMIT: usize = 4096;
        let Some(key) = marker_name(receipt.operation()) else {
            return false;
        };
        let name = format!("{key}.confirmed");
        let path = self.display.join(&name);
        let Ok(bytes) = serde_json::to_vec(receipt) else {
            return false;
        };
        if bytes.len() > LIMIT
            || self.is_claimed(receipt.operation()) != Some(true)
            || write_cap_immutable(self.attempts, &name, &path, &bytes).is_err()
        {
            return false;
        }
        read_regular_cap_bounded(self.attempts, &name, &path, LIMIT as u64)
            .is_ok_and(|stored| stored == bytes)
    }
}

impl<'a> RuntimeRuleAttemptJournal<'a> {
    pub fn new(attempts: &'a Dir, display: &'a Path) -> Self {
        Self { attempts, display }
    }
}

impl RuleAttemptJournalPort for RuntimeRuleAttemptJournal<'_> {
    fn claim_once(&self, operation: &Digest) -> AttemptClaim {
        let Some(marker) = marker_name(operation) else {
            return AttemptClaim::Unverifiable;
        };
        match write_cap_immutable(
            self.attempts,
            &marker,
            &self.display.join(&marker),
            operation.as_str().as_bytes(),
        ) {
            Ok(0) => AttemptClaim::NewlyRecorded,
            Ok(_) => AttemptClaim::AlreadyRecorded,
            Err(_) => AttemptClaim::Unverifiable,
        }
    }

    fn is_claimed(&self, operation: &Digest) -> Option<bool> {
        let marker = marker_name(operation)?;
        let expected = operation.as_str().as_bytes();
        match read_regular_cap_bounded(
            self.attempts,
            &marker,
            &self.display.join(&marker),
            expected.len() as u64,
        ) {
            Ok(actual) if actual == expected => Some(true),
            Err(ObserverError::Read { source, .. }) if source.kind() == ErrorKind::NotFound => {
                Some(false)
            }
            _ => None,
        }
    }
}

fn marker_name(operation: &Digest) -> Option<String> {
    let encoded = operation.as_str();
    encoded.parse::<Digest>().ok()?;
    Some(format!("{}.attempt", encoded.strip_prefix("sha256:")?))
}

pub mod parent_spend;
