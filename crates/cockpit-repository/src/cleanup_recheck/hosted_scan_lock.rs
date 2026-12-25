use std::time::{Duration, Instant};

use super::hosted_handoff_publication_rule::may_attempt_hosted_scan_lock;

pub(super) fn acquire_until<T>(
    deadline: Instant,
    mut try_lock: impl FnMut() -> Result<Option<T>, ()>,
) -> Option<T> {
    let mut retryable = true;
    while may_attempt_hosted_scan_lock!(Instant::now() < deadline, retryable) {
        match try_lock() {
            Ok(Some(lock)) => return (Instant::now() < deadline).then_some(lock),
            Ok(None) => std::thread::sleep(
                deadline
                    .saturating_duration_since(Instant::now())
                    .min(Duration::from_millis(25)),
            ),
            Err(()) => retryable = false,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::super::super::try_common_scan_lock;
    use super::*;

    #[test]
    fn hosted_scan_lock_recovers_after_real_contention() {
        let dir = tempfile::tempdir().unwrap();
        let mut owner = try_common_scan_lock(dir.path()).unwrap();
        assert!(owner.is_some());
        let mut attempts = 0;
        let acquired = acquire_until(Instant::now() + Duration::from_secs(1), || {
            attempts += 1;
            let result = try_common_scan_lock(dir.path());
            if attempts == 1 {
                assert!(matches!(result, Ok(None)));
                drop(owner.take());
            }
            result
        });
        assert!(acquired.is_some());
        assert_eq!(attempts, 2);
        assert!(try_common_scan_lock(dir.path()).unwrap().is_none());
    }

    #[test]
    fn hosted_scan_lock_skips_expired_and_stops_on_error() {
        assert_eq!(
            acquire_until::<()>(Instant::now(), || panic!("expired attempt")),
            None
        );
        let mut attempts = 0;
        let result = acquire_until::<()>(Instant::now() + Duration::from_secs(1), || {
            attempts += 1;
            Err(())
        });
        assert_eq!(result, None);
        assert_eq!(attempts, 1);
    }
}
