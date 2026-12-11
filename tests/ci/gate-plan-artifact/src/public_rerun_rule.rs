#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FreshInstallRoute {
    Fresh,
    Resume,
    Blocked,
}

macro_rules! fresh_install_route {
    ($exact_first_release:expr, $identity:expr, $receipts:expr) => {
        if $identity && $receipts {
            FreshInstallRoute::Resume
        } else if $exact_first_release && !$identity && !$receipts {
            FreshInstallRoute::Fresh
        } else {
            FreshInstallRoute::Blocked
        }
    };
}

pub(crate) use fresh_install_route;
