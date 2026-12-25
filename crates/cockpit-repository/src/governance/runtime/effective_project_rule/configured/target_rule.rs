macro_rules! same_configured_target {
    ($observed_selection:expr => $expected_selection:expr,
     $observed_checkout:expr => $expected_checkout:expr,
     $observed_remote:expr => $expected_remote:expr) => {
        same_configured_target!(
            $observed_selection == $expected_selection,
            $observed_checkout == $expected_checkout,
            $observed_remote == $expected_remote
        )
    };
    ($selection:expr, $checkout:expr, $remote:expr) => {
        $selection && $checkout && $remote
    };
}
pub(super) use same_configured_target;

#[cfg(test)]
mod tests {
    use super::super::{ConfiguredProjectSelection, ConfiguredRuleReviewError};
    use cockpit_protocol::DevelopmentBaseSelection;
    use std::{cell::Cell, path::Path};

    #[test]
    fn configured_target_requires_exact_selection_primary_path_and_remote_url() {
        let selected = ConfiguredProjectSelection {
            repository_id: "repository".into(),
            branch_selection: DevelopmentBaseSelection {
                remote: "origin".into(),
                branch: "main".into(),
            },
        };
        let primary = Path::new("primary");
        let url = "ssh://git@host/repository";
        let allowed =
            |selection: Result<&ConfiguredProjectSelection, &ConfiguredRuleReviewError>,
             checkout: Option<&Path>,
             remote: Option<&str>| {
                super::same_configured_target!(
                    selection => Ok(&selected), checkout => Some(primary), remote => Some(url)
                )
            };
        assert!(allowed(Ok(&selected), Some(primary), Some(url)));
        let changes: [fn(&mut ConfiguredProjectSelection); 3] = [
            |value| value.repository_id = "other repository".into(),
            |value| value.branch_selection.remote = "other remote".into(),
            |value| value.branch_selection.branch = "other branch".into(),
        ];
        for change in changes {
            let mut changed = selected.clone();
            change(&mut changed);
            assert!(!allowed(Ok(&changed), Some(primary), Some(url)));
        }
        let unavailable = ConfiguredRuleReviewError::Unconfigured;
        assert!(!allowed(Err(&unavailable), Some(primary), Some(url)));
        assert!(!allowed(Ok(&selected), Some(Path::new("other")), Some(url)));
        assert!(!allowed(Ok(&selected), None, Some(url)));
        assert!(!allowed(
            Ok(&selected),
            Some(primary),
            Some("ssh://git@other/repository")
        ));
        assert!(!allowed(Ok(&selected), Some(primary), None));
        let later_reads = Cell::new(0);
        assert!(!super::same_configured_target!(
            Err(&unavailable) => Ok(&selected),
            { later_reads.set(later_reads.get() + 1); Some(primary) } => Some(primary),
            { later_reads.set(later_reads.get() + 1); Some(url) } => Some(url)
        ));
        assert_eq!(later_reads.get(), 0);
    }
}
