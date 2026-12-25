macro_rules! fresh_reuse_receipt_observation_admissible {
    ($reused:expr, $reusable:expr, $macos:expr, $observation:expr) => {
        !$reused
            && $reusable
            && !$macos
            && matches!($observation, Some((true, true, false, false, None)))
    };
}

pub(super) use fresh_reuse_receipt_observation_admissible;

macro_rules! exact_fresh_reuse_inputs {
    ($reused:expr, $reusable:expr, $macos:expr, $observation:expr, $candidate:expr, $digest:expr) => {
        if fresh_reuse_receipt_observation_admissible!($reused, $reusable, $macos, $observation) {
            match ($candidate, $digest) {
                (Some(candidate), Some(digest)) => Some((candidate, digest)),
                _ => None,
            }
        } else {
            None
        }
    };
}

pub(super) use exact_fresh_reuse_inputs;

#[cfg(test)]
mod tests {
    #[test]
    fn fresh_receipt_requires_a_spawned_clean_complete_terminal_observation() {
        let clean = Some((true, true, false, false, None::<u8>));
        assert!(exact_fresh_reuse_inputs!(false, true, false, clean, Some(1), Some(2)).is_some());
        for observation in [
            None,
            Some((false, true, false, false, None)),
            Some((true, false, false, false, None)),
            Some((true, true, true, false, None)),
            Some((true, true, false, true, None)),
            Some((true, true, false, false, Some(3))),
        ] {
            assert!(
                exact_fresh_reuse_inputs!(false, true, false, observation, Some(1), Some(2))
                    .is_none()
            );
        }
    }
}
