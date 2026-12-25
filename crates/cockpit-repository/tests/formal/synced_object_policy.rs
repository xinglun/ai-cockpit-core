use vstd::prelude::*;

#[path = "../../../cockpit-core/src/governance/governance_rule_change/rule.rs"]
mod authority_rule;
use authority_rule::same_rule_authority;

#[path = "../../src/governance/runtime/managed_project_effect/configured_policy_session/selection_rule.rs"]
mod rule;
use rule::{
    available_synced_policy, exact_project_rule_enrollment, route_synced_policy_version_diagnostic,
    same_session_rule_refresh_may_adopt, select_synced_object_policy, synchronized_refresh_admission,
};

verus! {
    enum LocalObjectRuleConsistency {
        MatchesSynced,
        DivergedFromSync,
        Unavailable,
    }

    ghost struct SyncedPolicy {
        endpoint: Seq<u8>,
        approved_digest: Option<Seq<u8>>,
    }

    proof fn synchronized_rule_never_falls_back_to_local(
        synchronized: Option<SyncedPolicy>,
        endpoint: Seq<u8>,
        local: Option<Option<Seq<u8>>>,
    ) -> (selection: Option<(SyncedPolicy, LocalObjectRuleConsistency)>)
        ensures
            selection.is_some() <==> synchronized.is_some() && synchronized.unwrap().endpoint == endpoint,
            match selection {
                Some((effective, status)) =>
                    synchronized == Some(effective) &&
                    (matches!(status, LocalObjectRuleConsistency::MatchesSynced) <==>
                        local == Some(effective.approved_digest)) &&
                    (matches!(status, LocalObjectRuleConsistency::Unavailable) <==>
                        local.is_none()) &&
                    (matches!(status, LocalObjectRuleConsistency::DivergedFromSync) <==>
                        local.is_some() && local != Some(effective.approved_digest)),
                None => true,
            },
    {
        select_synced_object_policy!(
            synchronized, approved, endpoint => approved.endpoint,
            local, observed, observed => approved.approved_digest,
            exact_enrollment_identity, exact_policy_digests
        )
    }

    enum RefreshAdmission { EndpointChanged, EnrollmentLost, Adopt }

    proof fn current_session_cannot_reinterpret_enrollment_as_absence(
        previous_endpoint: Seq<u8>, endpoint: Seq<u8>,
        previous: Option<Seq<u8>>, observed: Option<Seq<u8>>,
    ) -> (accepted: bool)
        ensures accepted <==> previous_endpoint == endpoint && (previous.is_none() || observed.is_some()),
    {
        let admission = synchronized_refresh_admission!(
            endpoint => previous_endpoint, previous, observed, exact_enrollment_identity
        );
        matches!(admission, RefreshAdmission::Adopt)
    }

    proof fn synchronized_refresh_loss_never_masks_endpoint_change(
        previous_endpoint: Seq<u8>, endpoint: Seq<u8>,
        previous: Option<Seq<u8>>, observed: Option<Seq<u8>>,
    ) -> (admission: RefreshAdmission)
        ensures
            (admission is EndpointChanged) <==> previous_endpoint != endpoint,
            (admission is EnrollmentLost) <==> previous_endpoint == endpoint && previous.is_some() && observed.is_none(),
            (admission is Adopt) <==> previous_endpoint == endpoint && (previous.is_none() || observed.is_some()),
    {
        synchronized_refresh_admission!(endpoint => previous_endpoint, previous, observed, exact_enrollment_identity)
    }

    fn observed_enrollment_loss_invalidates_policy_availability<T>(
        snapshot: Option<T>, enrollment_lost: bool,
    ) -> (available: Option<T>)
        ensures available == if enrollment_lost { None } else { snapshot },
    {
        available_synced_policy!(snapshot, enrollment_lost)
    }

    #[derive(PartialEq, Eq)]
    enum Decision { ContinueIndependent, PermitExact, PolicyUnverified, RuleVersionChanged, OtherRefusal }

    spec fn exact_policy_digests(observed: Option<Seq<u8>>, live: Option<Seq<u8>>) -> bool {
        observed == live
    }

    proof fn version_conflict_only_refines_the_unverified_policy_diagnostic(
        decision: Decision, observed: Option<Seq<u8>>, live: Option<Seq<u8>>,
    ) -> (result: Decision)
        ensures result == if matches!(decision, Decision::PolicyUnverified) && observed != live {
            Decision::RuleVersionChanged
        } else { decision },
    {
        route_synced_policy_version_diagnostic!(
            decision, observed, live, Decision::PolicyUnverified, Decision::RuleVersionChanged,
            exact_policy_digests
        )
    }

    ghost struct RuleAuthorityVersion {
        epoch: u64,
        snapshot: Seq<u8>,
    }

    ghost enum ObjectRuleEnrollmentState {
        NeverEnrolled,
        Current(Seq<u8>),
        PreviouslyEnrolledMissing,
        Unknown,
    }

    ghost struct ObjectRuleEnrollment {
        repository: Seq<u8>,
        endpoint: Seq<u8>,
        reference: Seq<u8>,
        authority: RuleAuthorityVersion,
        state: ObjectRuleEnrollmentState,
    }

    spec fn exact_enrollment_identity(left: &Seq<u8>, right: &Seq<u8>) -> bool {
        *left == *right
    }

    spec fn exact_enrollment_authority(left: &RuleAuthorityVersion, right: &RuleAuthorityVersion) -> bool {
        same_rule_authority!(left.epoch, right.epoch,
            exact_enrollment_identity(&left.snapshot, &right.snapshot))
    }

    proof fn exact_independent_enrollment_is_required_for_a_configured_effect(
        enrollment: Option<ObjectRuleEnrollment>,
        repository: Seq<u8>, endpoint: Seq<u8>, reference: Seq<u8>,
        authority: RuleAuthorityVersion,
        observed: Option<&Seq<u8>>, live: Option<&Seq<u8>>,
    ) -> (accepted: bool)
        ensures accepted <==> match enrollment {
            Some(enrollment) =>
                enrollment.repository == repository && enrollment.endpoint == endpoint
                && enrollment.reference == reference && enrollment.authority == authority
                && authority.epoch != 0
                && match (enrollment.state, observed, live) {
                    (ObjectRuleEnrollmentState::NeverEnrolled, None, None) => true,
                    (ObjectRuleEnrollmentState::Current(digest), Some(observed), Some(live)) =>
                        digest == *observed && digest == *live,
                    _ => false,
                },
            None => false,
        },
    {
        exact_project_rule_enrollment!(
            enrollment, &repository, &endpoint, &reference, &authority, observed, live,
            exact_enrollment_identity, exact_enrollment_identity, exact_enrollment_authority
        )
    }

    #[cfg(cockpit_verus_negative_enrollment_attestation)]
    proof fn missing_or_conflicting_enrollment_attestation_cannot_authorize_effect() {
        let repository = seq![1u8];
        let endpoint = seq![2u8];
        let reference = seq![3u8];
        let authority = RuleAuthorityVersion { epoch: 1, snapshot: seq![4u8] };
        let rule = seq![5u8];
        let wrong_rule = seq![6u8];
        let missing = exact_independent_enrollment_is_required_for_a_configured_effect(
            None, repository, endpoint, reference, authority, None, None,
        );
        let previous = exact_independent_enrollment_is_required_for_a_configured_effect(
            Some(ObjectRuleEnrollment { repository, endpoint, reference, authority,
                state: ObjectRuleEnrollmentState::PreviouslyEnrolledMissing }),
            repository, endpoint, reference, authority, None, None,
        );
        let wrong = exact_independent_enrollment_is_required_for_a_configured_effect(
            Some(ObjectRuleEnrollment { repository, endpoint, reference, authority,
                state: ObjectRuleEnrollmentState::Current(wrong_rule) }),
            repository, endpoint, reference, authority, Some(&rule), Some(&rule),
        );
        let foreign = exact_independent_enrollment_is_required_for_a_configured_effect(
            Some(ObjectRuleEnrollment { repository, endpoint: seq![9u8], reference, authority,
                state: ObjectRuleEnrollmentState::NeverEnrolled }),
            repository, endpoint, reference, authority, None, None,
        );
        assert(missing || previous || wrong || foreign);
    }

    #[cfg(cockpit_verus_negative_enrollment_authority_epoch)]
    proof fn zero_epoch_enrollment_cannot_authorize_effect() {
        let repository = seq![1u8];
        let endpoint = seq![2u8];
        let reference = seq![3u8];
        let authority = RuleAuthorityVersion { epoch: 0, snapshot: seq![4u8] };
        let accepted = exact_independent_enrollment_is_required_for_a_configured_effect(
            Some(ObjectRuleEnrollment { repository, endpoint, reference, authority,
                state: ObjectRuleEnrollmentState::NeverEnrolled }),
            repository, endpoint, reference, authority, None, None,
        );
        assert(accepted);
    }

    #[cfg(cockpit_verus_negative_enrolled_rule_missing)]
    proof fn observed_missing_enrolled_rule_cannot_enable_or_expose_policy() {
        let endpoint = seq![1u8];
        let accepted = current_session_cannot_reinterpret_enrollment_as_absence(endpoint, endpoint, Some(seq![9u8]), None);
        let available = available_synced_policy!(Some(seq![9u8]), true);
        assert(accepted || available.is_some());
    }

    #[cfg(cockpit_verus_negative_policy_version_diagnostic)]
    proof fn conflicting_policy_version_cannot_hide_the_exact_diagnostic() {
        let result = version_conflict_only_refines_the_unverified_policy_diagnostic(
            Decision::PolicyUnverified, None, Some(seq![1u8]),
        );
        assert(result == Decision::PolicyUnverified);
    }

    #[cfg(cockpit_verus_negative)]
    proof fn local_rule_or_wrong_endpoint_cannot_mint_a_sync() {
        let endpoint = seq![1u8];
        let local_only = synchronized_rule_never_falls_back_to_local(None, endpoint, Some(Some(seq![7u8])));
        let wrong_endpoint = synchronized_rule_never_falls_back_to_local(
            Some(SyncedPolicy { endpoint, approved_digest: None }), seq![2u8], Some(None),
        );
        assert(local_only.is_some() || wrong_endpoint.is_some());
    }
}

fn main() {}
