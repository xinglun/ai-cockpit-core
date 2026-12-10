macro_rules! may_publish_retained_cleanup_request {
    ($owner_exact:expr, $request_exact:expr, $response_absent:expr) => {
        $owner_exact && $request_exact && $response_absent
    };
}

pub(super) use may_publish_retained_cleanup_request;
