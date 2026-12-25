pub(crate) enum BatchAuthorityGate {
    BindingChanged,
    ParentInactive,
    Expired,
    ParentExpired,
    Active,
}

macro_rules! batch_authority_gate {
    ($projection:expr => $member:expr, $policy:expr, $active:expr, $member_expired:expr, $parent_expired:expr) => {
        batch_authority_gate!(
            $projection.grant_id.as_ref() == Some(&$member.parent_grant_id),
            $projection.scope_digest.as_ref() == Some(&$member.scope_digest),
            $policy.agent_actor == $member.actor
                && $policy.authority_source == $member.authority_source,
            ($active)(&$projection.state),
            $member_expired,
            $parent_expired
        )
    };
    ($grant_matches:expr, $scope_matches:expr, $caller_matches:expr, $parent_active:expr, $member_expired:expr, $parent_expired:expr) => {
        if !($grant_matches && $scope_matches && $caller_matches) {
            BatchAuthorityGate::BindingChanged
        } else if !$parent_active {
            BatchAuthorityGate::ParentInactive
        } else if $member_expired {
            BatchAuthorityGate::Expired
        } else if $parent_expired {
            BatchAuthorityGate::ParentExpired
        } else {
            BatchAuthorityGate::Active
        }
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PreflightDecisionEvidenceState {
    Missing,
    Valid,
    Invalid,
    Corrected,
}

macro_rules! classify_preflight_correction {
    ($correction:expr) => {
        match $correction {
            Ok(true) => PreflightDecisionEvidenceState::Corrected,
            Ok(false) => PreflightDecisionEvidenceState::Valid,
            Err(_) => PreflightDecisionEvidenceState::Invalid,
        }
    };
}

pub(crate) use {batch_authority_gate, classify_preflight_correction};

macro_rules! native_task_action_admitted {
    ($active:expr, $closeout:expr, $delivery:expr, $allowed:expr) => {
        ($active || $closeout || $delivery) && $allowed
    };
}
pub(crate) use native_task_action_admitted;

macro_rules! batch_expiry_reached {
    ($expiry:expr, $now:expr) => {
        $expiry <= $now
    };
}

macro_rules! batch_parent_expiry_reached {
    ($expiry:expr, $observed:ident => $expired:expr) => {
        if let Some($observed) = $expiry {
            $expired
        } else {
            false
        }
    };
}

pub(crate) use {batch_expiry_reached, batch_parent_expiry_reached};
