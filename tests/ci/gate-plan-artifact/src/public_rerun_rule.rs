#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FreshInstallRoute {
    Fresh,
    Resume,
    Blocked,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FileObservation {
    Absent,
    Regular,
}

macro_rules! first_source_release_eligible {
    ($mode:expr, $from_tag:expr) => {
        match ($mode, $from_tag) {
            (Some(mode), Some(from_tag)) => mode == "source_only_release" && from_tag.is_empty(),
            _ => false,
        }
    };
}

macro_rules! fresh_install_route {
    ($mode:expr, $from_tag:expr, $identity:expr, $receipts:expr) => {
        match ($identity, $receipts) {
            (FileObservation::Regular, FileObservation::Regular) => FreshInstallRoute::Resume,
            (FileObservation::Absent, FileObservation::Absent)
                if first_source_release_eligible!($mode, $from_tag) =>
            {
                FreshInstallRoute::Fresh
            }
            _ => FreshInstallRoute::Blocked,
        }
    };
}

pub(crate) use {first_source_release_eligible, fresh_install_route};
