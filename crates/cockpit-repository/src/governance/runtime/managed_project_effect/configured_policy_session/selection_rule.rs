macro_rules! select_synced_object_policy {
    ($snapshot:expr, $held:ident, $endpoint:expr => $held_endpoint:expr,
        $local:expr, $observed:ident, $local_digest:expr => $approved_digest:expr,
        $identity_equal:expr, $digest_equal:expr) => {{
        match $snapshot {
            Some($held) if ($identity_equal)(&$endpoint, &$held_endpoint) => {
                let consistency = match $local {
                    Some($observed) if ($digest_equal)($local_digest, $approved_digest) => {
                        LocalObjectRuleConsistency::MatchesSynced
                    }
                    Some(_) => LocalObjectRuleConsistency::DivergedFromSync,
                    None => LocalObjectRuleConsistency::Unavailable,
                };
                Some(($held, consistency))
            }
            _ => None,
        }
    }};
}

pub(crate) use select_synced_object_policy;

macro_rules! same_session_rule_refresh_may_adopt {
    ($previous:expr, $observed:expr) => {
        $previous.is_none() || $observed.is_some()
    };
}

pub(crate) use same_session_rule_refresh_may_adopt;

macro_rules! synchronized_refresh_admission {
    ($endpoint:expr => $previous_endpoint:expr, $previous:expr, $observed:expr, $equal:expr) => {
        if !($equal)(&$endpoint, &$previous_endpoint) {
            RefreshAdmission::EndpointChanged
        } else if !same_session_rule_refresh_may_adopt!($previous, $observed) {
            RefreshAdmission::EnrollmentLost
        } else {
            RefreshAdmission::Adopt
        }
    };
}

pub(crate) use synchronized_refresh_admission;

macro_rules! available_synced_policy {
    ($snapshot:expr, $enrollment_lost:expr) => {
        if $enrollment_lost { None } else { $snapshot }
    };
}

pub(crate) use available_synced_policy;

macro_rules! route_synced_policy_version_diagnostic {
    ($decision:expr, $observed:expr, $live:expr, $unverified:pat, $version_changed:expr, $exact:expr) => {
        match $decision {
            $unverified if !($exact)($observed, $live) => $version_changed,
            decision => decision,
        }
    };
}

pub(crate) use route_synced_policy_version_diagnostic;

macro_rules! exact_project_rule_enrollment {
    ($enrollment:expr, $repository:expr, $endpoint:expr, $reference:expr, $authority:expr, $observed:expr, $live:expr, $digest_equal:expr, $reference_equal:expr, $authority_equal:expr) => {
        match $enrollment {
            Some(enrollment)
                if ($digest_equal)(&enrollment.repository, $repository)
                    && ($digest_equal)(&enrollment.endpoint, $endpoint)
                    && ($reference_equal)(&enrollment.reference, $reference)
                    && ($authority_equal)(&enrollment.authority, $authority) =>
            {
                match (&enrollment.state, $observed, $live) {
                    (ObjectRuleEnrollmentState::NeverEnrolled, None, None) => true,
                    (ObjectRuleEnrollmentState::Current(digest), Some(observed), Some(live)) => {
                        ($digest_equal)(digest, observed) && ($digest_equal)(digest, live)
                    }
                    _ => false,
                }
            }
            _ => false,
        }
    };
}

pub(crate) use exact_project_rule_enrollment;
