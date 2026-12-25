macro_rules! ordinary_local_route_context_exact {
    ($request:expr, $stage:expr, $local:expr, $runtime:expr, $eq:expr) => {
        ($eq)(&$request.stage, $stage)
            && ($eq)(&$request.runner, $local)
            && ($eq)(&$request.runtime_digest, $runtime)
    };
}
macro_rules! ordinary_base_context_exact {
    ($request:expr, $base:expr, $eq:expr) => {
        $base.is_none() || ($eq)(&$request.base_commit, $base)
    };
}
macro_rules! ordinary_receipt_route_metadata_exact {
    ($plan:expr, $repo:expr, $runtime_version:expr, $runtime_digest:expr, $wi:expr,
     $expected_plan:expr, $expected_repo:expr, $expected_runtime_version:expr,
     $expected_runtime_digest:expr, $expected_wi:expr, $eq:expr) => {
        ($eq)($plan, &Some($expected_plan))
            && ($eq)($repo, &Some($expected_repo))
            && ($eq)($runtime_version, &Some($expected_runtime_version))
            && ($eq)($runtime_digest, &Some($expected_runtime_digest))
            && ($wi.is_none() || ($eq)($wi, &Some($expected_wi)))
    };
}
pub(super) use {
    ordinary_base_context_exact, ordinary_local_route_context_exact,
    ordinary_receipt_route_metadata_exact,
};
