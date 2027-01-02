use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "FileSizeLimitInput")]
pub struct FileSizeLimits {
    yellow_bytes: u64,
    red_bytes: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileSizeLimitInput {
    yellow_bytes: u64,
    red_bytes: u64,
}

impl TryFrom<FileSizeLimitInput> for FileSizeLimits {
    type Error = &'static str;

    fn try_from(input: FileSizeLimitInput) -> Result<Self, Self::Error> {
        Self::new(input.yellow_bytes, input.red_bytes)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileSizeRedAction {
    ReportOnly,
    Block,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileSizeDisposition {
    Green,
    Yellow,
    RedReported,
    RedGrandfathered,
    RedBlocking,
}

impl FileSizeLimits {
    pub const fn new(yellow_bytes: u64, red_bytes: u64) -> Result<Self, &'static str> {
        if yellow_bytes == 0 || yellow_bytes >= red_bytes {
            return Err("file-size limits require 0 < yellow_bytes < red_bytes");
        }
        Ok(Self {
            yellow_bytes,
            red_bytes,
        })
    }

    pub const fn green_max(self) -> u64 {
        self.yellow_bytes - 1
    }

    pub const fn red_limit(self) -> u64 {
        self.red_bytes
    }

    pub fn classify(
        self,
        current_bytes: u64,
        same_existing_path_bytes: Option<u64>,
        action: FileSizeRedAction,
    ) -> FileSizeDisposition {
        crate::file_size_exit_rule::classify_file_size!(
            self.yellow_bytes,
            self.red_bytes,
            current_bytes,
            same_existing_path_bytes,
            action
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{FileSizeDisposition::*, FileSizeLimits, FileSizeRedAction::*};

    #[test]
    fn threshold_and_debt_only_cover_a_non_growing_existing_path() {
        let limits = FileSizeLimits::new(800, 1000).unwrap();
        for (size, debt, action, expected) in [
            (799, None, Block, Green),
            (800, None, Block, Yellow),
            (1000, None, Block, Yellow),
            (1001, None, Block, RedBlocking),
            (1001, Some(1000), Block, RedBlocking),
            (1001, Some(1001), Block, RedGrandfathered),
            (1001, Some(1002), Block, RedGrandfathered),
            (1002, Some(1001), Block, RedBlocking),
            (799, Some(1002), ReportOnly, Green),
            (800, Some(1002), ReportOnly, Yellow),
            (1000, Some(1002), ReportOnly, Yellow),
            (1001, None, ReportOnly, RedReported),
            (1001, Some(1000), ReportOnly, RedReported),
            (1001, Some(1001), ReportOnly, RedGrandfathered),
            (1001, Some(1002), ReportOnly, RedGrandfathered),
            (1002, Some(1001), ReportOnly, RedReported),
            (1002, None, ReportOnly, RedReported),
        ] {
            assert_eq!(limits.classify(size, debt, action), expected);
        }
        assert_eq!(limits.green_max(), 799);
        assert_eq!(limits.red_limit(), 1000);
        assert!(FileSizeLimits::new(0, 1000).is_err());
        assert!(FileSizeLimits::new(1000, 1000).is_err());
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FileSizeExit {
    Continue,
    RetryObservation,
    RepairAndRetry,
}

pub const fn select_file_size_exit(
    action: FileSizeRedAction,
    unavailable: Option<&str>,
    blocked: usize,
) -> FileSizeExit {
    crate::file_size_exit_rule::file_size_exit!(action, unavailable, blocked)
}

#[cfg(test)]
mod exit_tests {
    use super::*;

    #[test]
    fn exit_classification_covers_both_policies_and_observation_states() {
        use FileSizeExit::*;
        use FileSizeRedAction::*;
        for (action, unavailable, blocked, expected) in [
            (ReportOnly, Some("unavailable"), 0, Continue),
            (ReportOnly, Some("unavailable"), 2, Continue),
            (ReportOnly, None, 0, Continue),
            (ReportOnly, None, 2, Continue),
            (Block, Some("unavailable"), 0, RetryObservation),
            (Block, Some("unavailable"), 2, RetryObservation),
            (Block, None, 0, Continue),
            (Block, None, 2, RepairAndRetry),
        ] {
            assert_eq!(
                select_file_size_exit(action, unavailable, blocked),
                expected
            );
        }
    }
}
