use crate::{Digest, ObserverError, task_authorization::native_record_bytes};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FinalEffectAuthorityRefusal {
    Unavailable,
    Changed,
}

impl FinalEffectAuthorityRefusal {
    pub(crate) fn guidance(&self) -> &'static str {
        match self {
            Self::Unavailable => {
                "Current effect authority could not be verified; inspect the original Work Item and its exact approval before trying again."
            }
            Self::Changed => {
                "The exact effect approval changed; inspect the current Work Item and re-confirm its intended scope before trying again."
            }
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum FinalEffectAuthority {
    OrdinaryContract(Digest),
    ExactClose {
        archived_contract: Digest,
        close_decision: Digest,
        apply: Digest,
    },
    CurrentDelegation(Digest, Digest),
}

impl FinalEffectAuthority {
    pub(crate) fn require_current(
        &self,
        observed: Option<Self>,
    ) -> Result<(), FinalEffectAuthorityRefusal> {
        match observed {
            Some(current) if self == &current => Ok(()),
            Some(_) => Err(FinalEffectAuthorityRefusal::Changed),
            None => Err(FinalEffectAuthorityRefusal::Unavailable),
        }
    }
}

pub(crate) struct ExactCloseAuthoritySource {
    contract: PathBuf,
    close: PathBuf,
}

impl ExactCloseAuthoritySource {
    pub(crate) fn new(work_item_id: &str) -> Self {
        Self {
            contract: format!(".ai/work-items/archive/{work_item_id}.contract.json").into(),
            close: format!(".ai/decisions/{work_item_id}.close.json").into(),
        }
    }

    pub(crate) fn read(&self, root: &Path) -> Result<ExactCloseRecords, ObserverError> {
        Ok(ExactCloseRecords {
            contract: native_record_bytes(root, &self.contract)?,
            close: native_record_bytes(root, &self.close)?,
        })
    }

    pub(crate) fn observe(&self, root: &Path, apply: &Digest) -> Option<FinalEffectAuthority> {
        Some(self.read(root).ok()?.authority(apply))
    }
}

pub(crate) struct ExactCloseRecords {
    pub(crate) contract: Vec<u8>,
    pub(crate) close: Vec<u8>,
}

impl ExactCloseRecords {
    pub(crate) fn authority(&self, apply: &Digest) -> FinalEffectAuthority {
        FinalEffectAuthority::ExactClose {
            archived_contract: Digest::sha256_bytes(&self.contract),
            close_decision: Digest::sha256_bytes(&self.close),
            apply: apply.clone(),
        }
    }
}
