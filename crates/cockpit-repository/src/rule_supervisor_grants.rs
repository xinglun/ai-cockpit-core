use crate::governance::rule_publication::rule_publication_operation_id;
use crate::governance::rule_publication::supervisor_entry::{
    AuthenticatedRuleSupervisorSession, VerifiedOriginalRulePublication,
    VerifiedRulePublicationReview, VerifiedRuleRevocation,
};
use crate::governance::rule_publication::{
    RulePublicationPort, supervisor_entry::RuleSupervisorRevocationPort,
};
use crate::rule_supervisor_transport::{
    ConnectedRuleSupervisorIo, VerifiedRuleSupervisorConnection,
    serve_connected_rule_supervisor_once,
};
use cockpit_core::{Digest, governance::governance_rule_change::RuleAuthorityVersion};
use ed25519_dalek::{Signature, VerifyingKey};
use std::{io, time::Duration};

pub enum ProvisionedRuleAction {
    Publish(VerifiedRulePublicationReview),
    Inspect {
        operation: Digest,
        original: VerifiedOriginalRulePublication,
    },
    Revoke(VerifiedRuleRevocation),
}

pub struct ProvisionedRuleGrant {
    endpoint: Digest,
    workload_key: VerifyingKey,
    action: ProvisionedRuleAction,
}

impl ProvisionedRuleGrant {
    pub fn new(
        fixed_endpoint: Digest,
        workload_key: &[u8; 32],
        action: ProvisionedRuleAction,
    ) -> Option<Self> {
        fixed_endpoint.as_str().parse::<Digest>().ok()?;
        let scope = match &action {
            ProvisionedRuleAction::Publish(review) => &review.binding.endpoint,
            ProvisionedRuleAction::Inspect { original, .. } => &original.review.binding.endpoint,
            ProvisionedRuleAction::Revoke(approved) => &approved.endpoint,
        };
        if let ProvisionedRuleAction::Inspect {
            operation,
            original,
        } = &action
            && (*operation
                != rule_publication_operation_id(&original.review.binding, &original.review.digest)
                || Digest::sha256_bytes(&original.rules) != original.review.binding.candidate)
        {
            return None;
        }
        if scope != &fixed_endpoint {
            return None;
        }
        Some(Self {
            endpoint: fixed_endpoint,
            workload_key: VerifyingKey::from_bytes(workload_key).ok()?,
            action,
        })
    }

    pub fn challenge_on<'a>(
        &'a self,
        launcher_channel_binding: &'a Digest,
    ) -> Option<PendingRuleGrant<'a>> {
        launcher_channel_binding.as_str().parse::<Digest>().ok()?;
        Some(PendingRuleGrant {
            configured: self,
            launcher_channel_binding,
        })
    }
}

pub struct PendingRuleGrant<'a> {
    configured: &'a ProvisionedRuleGrant,
    launcher_channel_binding: &'a Digest,
}

impl<'a> PendingRuleGrant<'a> {
    pub fn challenge_bytes(&self) -> Vec<u8> {
        let mut binding = b"ai-cockpit/rule-supervisor-workload/v1\0".to_vec();
        binding.extend_from_slice(self.configured.endpoint.as_str().as_bytes());
        binding.extend_from_slice(self.launcher_channel_binding.as_str().as_bytes());
        match &self.configured.action {
            ProvisionedRuleAction::Publish(approved) => {
                binding.push(1);
                let operation = rule_publication_operation_id(&approved.binding, &approved.digest);
                binding.extend_from_slice(operation.as_str().as_bytes());
            }
            ProvisionedRuleAction::Inspect { operation, .. } => {
                binding.push(2);
                binding.extend_from_slice(operation.as_str().as_bytes());
            }
            ProvisionedRuleAction::Revoke(approved) => {
                binding.push(3);
                binding.extend_from_slice(&approved.expected.epoch.to_be_bytes());
                let snapshot = Digest::sha256_bytes(approved.expected.snapshot.as_str().as_bytes());
                binding.extend_from_slice(snapshot.as_str().as_bytes());
            }
        }
        binding
    }

    pub fn authenticate(self, signature: &[u8; 64]) -> Option<AuthenticatedRuleGrant<'a>> {
        self.configured
            .workload_key
            .verify_strict(&self.challenge_bytes(), &Signature::from_bytes(signature))
            .ok()?;
        Some(AuthenticatedRuleGrant {
            action: &self.configured.action,
            launcher_channel_binding: self.launcher_channel_binding,
        })
    }
}

pub struct AuthenticatedRuleGrant<'a> {
    action: &'a ProvisionedRuleAction,
    launcher_channel_binding: &'a Digest,
}

impl AuthenticatedRuleGrant<'_> {
    pub fn serve_one_connected(
        self,
        stream: impl ConnectedRuleSupervisorIo,
        deadline: Duration,
        publication: &mut impl RulePublicationPort,
        revocation: &mut impl RuleSupervisorRevocationPort,
    ) -> io::Result<()> {
        let connection =
            VerifiedRuleSupervisorConnection::new(self.launcher_channel_binding, &self);
        serve_connected_rule_supervisor_once(
            stream,
            deadline,
            connection.as_ref(),
            publication,
            revocation,
        )
    }
}

impl AuthenticatedRuleSupervisorSession for AuthenticatedRuleGrant<'_> {
    fn authorize_publication(
        &self,
        requested_review: &Digest,
    ) -> Option<VerifiedRulePublicationReview> {
        match self.action {
            ProvisionedRuleAction::Publish(approved) if &approved.digest == requested_review => {
                Some(approved.clone())
            }
            _ => None,
        }
    }

    fn authorize_inspection(
        &self,
        requested_operation: &Digest,
    ) -> Option<VerifiedOriginalRulePublication> {
        match self.action {
            ProvisionedRuleAction::Inspect {
                operation,
                original,
            } if operation == requested_operation => Some(original.clone()),
            _ => None,
        }
    }

    fn authorize_revocation(
        &self,
        requested: &RuleAuthorityVersion,
    ) -> Option<VerifiedRuleRevocation> {
        match self.action {
            ProvisionedRuleAction::Revoke(approved) if &approved.expected == requested => {
                Some(approved.clone())
            }
            _ => None,
        }
    }
}
