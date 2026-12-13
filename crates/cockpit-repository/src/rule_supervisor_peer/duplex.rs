use super::{RulePeerAction, RulePeerChallenge, VerifiedRulePeerProof};
use crate::governance::rule_publication::{
    RulePublicationRequest,
    supervisor_entry::{MAX_SUPERVISOR_REQUEST, Request as WireRequest},
};
use crate::rule_supervisor_transport::{
    RuleSupervisorDenialReason,
    wire_reply::{WireReply, WireStatus as Status},
};
use cockpit_core::{Digest, governance::governance_rule_change::RuleAuthorityVersion};
use std::{io, time::Duration};

mod request_rule;
use request_rule::may_exchange_rule_command;

const MAX_REPLY_BYTES: usize = 1024;
const FRAME_HEADER_BYTES: usize = size_of::<u32>();

pub trait CoupledRuleSupervisor {
    fn peer_proof(&self) -> Option<&VerifiedRulePeerProof>;
    fn exchange_once(
        self,
        frame: &[u8],
        maximum_reply: usize,
        budget: Duration,
    ) -> io::Result<Vec<u8>>;
}

pub enum RuleCommand<'a> {
    Publish(&'a RulePublicationRequest<'a>),
    Inspect(&'a Digest),
    Revoke(&'a RuleAuthorityVersion),
}

#[derive(Debug, Eq, PartialEq)]
pub enum OneShotRuleOutcome {
    Published(Digest),
    OriginalPublicationObserved(Digest),
    Revoked,
    Denied(OneShotRuleDenial),
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OneShotRuleDenial {
    LocalPeerUnverified,
    LocalBudgetUnavailable,
    LocalRequestInvalid,
    RemoteUnsupported,
    RemoteInvalidFrame,
    RemoteBindingMismatch,
    RemoteInvalidRequest,
    RemoteAuthorizationUnavailable,
    RemoteRevocationDenied,
    RemoteRule(RuleSupervisorDenialReason),
}

pub fn exchange_rule_command(
    channel: impl CoupledRuleSupervisor,
    expected: &RulePeerChallenge,
    command: RuleCommand<'_>,
    budget: Duration,
) -> OneShotRuleOutcome {
    use OneShotRuleDenial as Denial;
    let peer = channel
        .peer_proof()
        .is_some_and(|proof| proof.challenge() == expected);
    if !peer {
        return OneShotRuleOutcome::Denied(Denial::LocalPeerUnverified);
    }
    if budget.is_zero() {
        return OneShotRuleOutcome::Denied(Denial::LocalBudgetUnavailable);
    }
    let Some((operation, wire)) = command.prepare(expected, peer) else {
        return OneShotRuleOutcome::Denied(Denial::LocalRequestInvalid);
    };
    let Some(frame) = encode_frame(&expected.channel_nonce, &wire) else {
        return OneShotRuleOutcome::Denied(Denial::LocalRequestInvalid);
    };
    channel
        .exchange_once(&frame, MAX_REPLY_BYTES, budget)
        .ok()
        .and_then(|reply| decode_reply(operation, &reply))
        .unwrap_or(OneShotRuleOutcome::Unknown)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Operation {
    Publish,
    Inspect,
    Revoke,
}

impl<'a> RuleCommand<'a> {
    fn prepare(
        self,
        expected: &RulePeerChallenge,
        live_peer: bool,
    ) -> Option<(Operation, WireRequest)> {
        if !live_peer {
            return None;
        }
        match (self, &expected.action) {
            (Self::Publish(request), RulePeerAction::Publish(exact))
                if may_exchange_rule_command!(
                    live_peer,
                    request.reviewed.endpoint == expected.endpoint,
                    review_inputs_are_canonical(request) && request.operation_id() == *exact,
                    request.rules.len() <= MAX_SUPERVISOR_REQUEST
                        && Digest::sha256_bytes(request.rules) == request.reviewed.candidate
                ) =>
            {
                Some((
                    Operation::Publish,
                    WireRequest::Publish {
                        review: request.review_digest.as_str().to_owned(),
                        rules: std::str::from_utf8(request.rules).ok()?.to_owned(),
                    },
                ))
            }
            (Self::Inspect(actual), RulePeerAction::Inspect(exact))
                if may_exchange_rule_command!(live_peer, true, actual == exact, true) =>
            {
                Some((
                    Operation::Inspect,
                    WireRequest::Inspect {
                        operation: actual.as_str().to_owned(),
                    },
                ))
            }
            (Self::Revoke(version), RulePeerAction::Revoke { epoch, snapshot })
                if may_exchange_rule_command!(
                    live_peer,
                    true,
                    version.epoch == *epoch,
                    version.snapshot == *snapshot
                ) =>
            {
                Some((
                    Operation::Revoke,
                    WireRequest::Revoke {
                        expected_epoch: version.epoch,
                        expected_snapshot: version.snapshot.as_str().to_owned(),
                    },
                ))
            }
            _ => None,
        }
    }
}

fn review_inputs_are_canonical(request: &RulePublicationRequest<'_>) -> bool {
    let bound = request.reviewed;
    bound.authority.epoch != 0
        && [
            Some(request.review_digest),
            Some(&bound.product_policy),
            Some(&bound.candidate),
            Some(&bound.authority.snapshot),
            bound.parent.as_ref(),
        ]
        .into_iter()
        .flatten()
        .all(|digest| digest.as_str().parse::<Digest>().is_ok())
}

fn encode_frame(nonce: &Digest, request: &WireRequest) -> Option<Vec<u8>> {
    let body = serde_json::to_vec(request).ok()?;
    if body.len() > MAX_SUPERVISOR_REQUEST {
        return None;
    }
    let nonce = nonce.as_str().as_bytes();
    let body_len = u32::try_from(nonce.len().checked_add(body.len())?).ok()?;
    let mut frame = Vec::with_capacity(FRAME_HEADER_BYTES + body_len as usize);
    frame.extend_from_slice(&body_len.to_be_bytes());
    frame.extend_from_slice(nonce);
    frame.extend_from_slice(&body);
    Some(frame)
}

fn decode_reply(operation: Operation, frame: &[u8]) -> Option<OneShotRuleOutcome> {
    use {OneShotRuleDenial as Denial, OneShotRuleOutcome as Outcome};
    if frame.len() > MAX_REPLY_BYTES {
        return None;
    }
    let (header, body) = frame.split_at_checked(FRAME_HEADER_BYTES)?;
    if u32::from_be_bytes(header.try_into().ok()?) as usize != body.len() {
        return None;
    }
    let reply: WireReply<Digest> = serde_json::from_slice(body).ok()?;
    match (reply.status, reply.revision, reply.reason) {
        (Status::Published, Some(revision), None) if operation == Operation::Publish => {
            Some(Outcome::Published(revision.as_str().parse().ok()?))
        }
        (Status::OriginalPublicationObserved, Some(revision), None)
            if operation == Operation::Inspect =>
        {
            Some(Outcome::OriginalPublicationObserved(
                revision.as_str().parse().ok()?,
            ))
        }
        (Status::Revoked, None, None) if operation == Operation::Revoke => Some(Outcome::Revoked),
        (Status::Denied, None, Some(reason)) if operation != Operation::Revoke => {
            Some(Outcome::Denied(Denial::RemoteRule(reason)))
        }
        (Status::Denied, None, None) if operation == Operation::Revoke => {
            Some(Outcome::Denied(Denial::RemoteRevocationDenied))
        }
        (Status::Unsupported, None, None) => Some(Outcome::Denied(Denial::RemoteUnsupported)),
        (Status::InvalidFrame, None, None) => Some(Outcome::Denied(Denial::RemoteInvalidFrame)),
        (Status::BindingMismatch, None, None) => {
            Some(Outcome::Denied(Denial::RemoteBindingMismatch))
        }
        (Status::InvalidRequest, None, None) => Some(Outcome::Denied(Denial::RemoteInvalidRequest)),
        (Status::AuthorizationUnavailable, None, None) => {
            Some(Outcome::Denied(Denial::RemoteAuthorizationUnavailable))
        }
        (Status::AwaitingObservation, None, None) => Some(Outcome::Unknown),
        _ => None,
    }
}
