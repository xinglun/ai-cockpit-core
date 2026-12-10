macro_rules! detected_requests_profile_reuse {
    ($explicit:expr) => {
        !$explicit
    };
}

pub(super) use detected_requests_profile_reuse;
