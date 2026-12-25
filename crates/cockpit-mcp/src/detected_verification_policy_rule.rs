macro_rules! detected_requests_profile_reuse {
    ($explicit:expr) => {
        !$explicit
    };
}

pub(super) use detected_requests_profile_reuse;

macro_rules! detected_request_policy {
    ($request:expr, $profile:expr, $never_reuse:expr) => {
        if detected_requests_profile_reuse!($request.is_some()) {
            $profile
        } else {
            $never_reuse
        }
    };
}

pub(super) use detected_request_policy;
