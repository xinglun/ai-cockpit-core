use anyhow::{Context, Result};

pub(super) fn start_index<'a>(
    requested: Option<&str>,
    mut current: impl Iterator<Item = &'a str>,
) -> Result<usize> {
    requested.map_or(Ok(0), |requested| {
        current.position(|id| id == requested).with_context(|| {
            format!("diagnostic check is not executable in this preflight plan: {requested}")
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local_repository_gates::impact_handoff_rule::permits_authoritative_completion;

    #[test]
    fn diagnostic_suffix_never_certifies_the_pending_prefix() {
        let ids = ["first", "failed", "later"];
        assert_eq!(start_index(Some("failed"), ids.into_iter()).unwrap(), 1);
        assert!(start_index(Some("missing"), ids.into_iter()).is_err());
        for (fresh, no_pending, expected) in [
            (false, false, false),
            (false, true, false),
            (true, false, false),
            (true, true, true),
        ] {
            assert_eq!(
                permits_authoritative_completion!(
                    if fresh { None::<u8> } else { Some(1) },
                    if no_pending { 0 } else { 1 }
                ),
                expected
            );
        }
    }
}
