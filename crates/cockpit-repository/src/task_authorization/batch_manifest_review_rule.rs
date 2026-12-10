macro_rules! batch_manifest_review_route {
    ($prior:expr, $stored:ident => $same_manifest:expr, $same_review:expr, $same_version:expr, $same_runtime:expr) => {
        match $prior {
            None => (true, None),
            Some($stored) if $same_manifest && $same_review && $same_version && $same_runtime => {
                (false, Some($stored))
            }
            Some(_) => (false, None),
        }
    };
}

pub(super) use batch_manifest_review_route;
