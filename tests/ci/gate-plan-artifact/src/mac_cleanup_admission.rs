macro_rules! mac_cleanup_cli_may_reuse {
    ($eq:ident, $regular:expr, $original_scope:expr => $scope:expr,
        $original_sha:expr => $actual_sha:expr) => {
        $regular && $eq!($original_scope, $scope) && $eq!($original_sha, $actual_sha)
    };
}

pub(crate) use mac_cleanup_cli_may_reuse;

macro_rules! exact_mac_cleanup_eq {
    ($left:expr, $right:expr) => {
        $left == $right
    };
}

pub(crate) use exact_mac_cleanup_eq;
