macro_rules! attempt_route {
    ($claim:expr) => {
        match $claim {
            AttemptClaim::NewlyRecorded => AttemptRoute::CommitOnce,
            AttemptClaim::AlreadyRecorded => AttemptRoute::ObserveExisting,
            AttemptClaim::Unverifiable => AttemptRoute::AwaitEvidence,
        }
    };
}

macro_rules! same_review_receipt {
    ($same:expr) => {
        $same
    };
}

macro_rules! bind_candidate {
    ($draft:expr, $exact:expr) => {
        match $draft {
            Err(error) => Err(CandidateRejection::Draft(error)),
            Ok(_) if !$exact => Err(CandidateRejection::BytesChanged),
            Ok(_) => Ok(()),
        }
    };
}

macro_rules! exact_rule_runtime_record {
    ($supported:expr, $stored_operation_matches:expr, $reconstructed_operation_matches:expr) => {
        $supported && $stored_operation_matches && $reconstructed_operation_matches
    };
}

pub(crate) use {attempt_route, bind_candidate, exact_rule_runtime_record, same_review_receipt};
