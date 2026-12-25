use std::{collections::BTreeSet, str::FromStr};
use thiserror::Error;

pub mod candidate_certificate;
mod candidate_certificate_rule;
mod configured_publication_selector_rule;
mod selector_rule;
use candidate_certificate_rule::protected_rule_effect;
use configured_publication_selector_rule::{
    configured_publication_destination, configured_publication_target,
};
use selector_rule::{
    has_exact_destination_shape, project_rule_effect_uses_destination, project_rule_retained,
};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ProjectRuleEffect {
    ReadProtected,
    Write,
    Export,
    Publish,
    Delete,
}

impl TryFrom<super::governance_assurance::Effect> for ProjectRuleEffect {
    type Error = ProjectRuleDefinitionError;

    fn try_from(effect: super::governance_assurance::Effect) -> Result<Self, Self::Error> {
        use super::governance_assurance::Effect;
        protected_rule_effect!(effect).ok_or(ProjectRuleDefinitionError::UnsupportedEffect)
    }
}

impl FromStr for ProjectRuleEffect {
    type Err = ProjectRuleDefinitionError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "read_protected" => Ok(Self::ReadProtected),
            "write" => Ok(Self::Write),
            "export" => Ok(Self::Export),
            "publish" => Ok(Self::Publish),
            "delete" => Ok(Self::Delete),
            _ => Err(ProjectRuleDefinitionError::UnsupportedEffect),
        }
    }
}

impl ProjectRuleEffect {
    pub const fn uses_destination(self) -> bool {
        project_rule_effect_uses_destination!(self)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProjectRuleRestriction {
    Deny,
    RequireReview,
}

impl FromStr for ProjectRuleRestriction {
    type Err = ProjectRuleDefinitionError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "deny" => Ok(Self::Deny),
            "require_review" => Ok(Self::RequireReview),
            _ => Err(ProjectRuleDefinitionError::UnsupportedRestriction),
        }
    }
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ProjectRuleId(String);

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ProjectRuleTarget(String);

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ProjectRuleDestination(String);

macro_rules! impl_identifier {
    ($type:ident, $error:ident) => {
        impl FromStr for $type {
            type Err = ProjectRuleDefinitionError;

            fn from_str(value: &str) -> Result<Self, Self::Err> {
                if !is_canonical_id(value) {
                    return Err(ProjectRuleDefinitionError::$error);
                }
                Ok(Self(value.to_owned()))
            }
        }

        impl $type {
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }
    };
}

impl_identifier!(ProjectRuleId, InvalidRuleId);
impl_identifier!(ProjectRuleTarget, InvalidTarget);
impl_identifier!(ProjectRuleDestination, InvalidDestination);

fn is_canonical_id(value: &str) -> bool {
    let bytes = value.as_bytes();
    let alphanum = |byte: &u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    bytes.len() <= 64
        && bytes.first().is_some_and(alphanum)
        && bytes.last().is_some_and(alphanum)
        && bytes.iter().all(|byte| alphanum(byte) || *byte == b'-')
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ProjectRuleSelector {
    effect: ProjectRuleEffect,
    target: ProjectRuleTarget,
    destination: Option<ProjectRuleDestination>,
}

impl ProjectRuleSelector {
    pub fn configured_publication() -> Self {
        Self {
            effect: ProjectRuleEffect::Publish,
            target: ProjectRuleTarget(configured_publication_target!().into()),
            destination: Some(ProjectRuleDestination(
                configured_publication_destination!().into(),
            )),
        }
    }

    pub fn new(
        effect: ProjectRuleEffect,
        target: ProjectRuleTarget,
        destination: Option<ProjectRuleDestination>,
    ) -> Result<Self, ProjectRuleDefinitionError> {
        if !has_exact_destination_shape!(effect.uses_destination(), destination.is_some()) {
            return Err(ProjectRuleDefinitionError::DestinationShape);
        }
        Ok(Self {
            effect,
            target,
            destination,
        })
    }

    pub const fn effect(&self) -> ProjectRuleEffect {
        self.effect
    }

    pub const fn target(&self) -> &ProjectRuleTarget {
        &self.target
    }

    pub const fn destination(&self) -> Option<&ProjectRuleDestination> {
        self.destination.as_ref()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectRule {
    id: ProjectRuleId,
    selector: ProjectRuleSelector,
    restriction: ProjectRuleRestriction,
}

impl ProjectRule {
    pub const fn new(
        id: ProjectRuleId,
        selector: ProjectRuleSelector,
        restriction: ProjectRuleRestriction,
    ) -> Self {
        Self {
            id,
            selector,
            restriction,
        }
    }

    pub const fn id(&self) -> &ProjectRuleId {
        &self.id
    }

    pub const fn selector(&self) -> &ProjectRuleSelector {
        &self.selector
    }

    pub const fn restriction(&self) -> ProjectRuleRestriction {
        self.restriction
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectRuleDraft(Vec<ProjectRule>);

impl ProjectRuleDraft {
    pub fn new(mut rules: Vec<ProjectRule>) -> Result<Self, ProjectRuleSetError> {
        let mut ids = BTreeSet::new();
        let mut selectors = BTreeSet::new();
        for (index, rule) in rules.iter().enumerate() {
            if !ids.insert(rule.id()) {
                return Err(ProjectRuleSetError::DuplicateRuleId { index });
            }
            if !selectors.insert(rule.selector()) {
                return Err(ProjectRuleSetError::DuplicateSelector { index });
            }
        }
        rules.sort_unstable_by(|left, right| left.id().cmp(right.id()));
        Ok(Self(rules))
    }

    /// Whether every rule in `self` survives in `next`, unchanged or tightened.
    pub fn is_retained_by(&self, next: &Self) -> bool {
        use ProjectRuleRestriction::Deny;
        self.0.iter().all(|old| {
            next.0.iter().any(|new| {
                project_rule_retained!(
                    old.selector == new.selector,
                    matches!(old.restriction, Deny),
                    matches!(new.restriction, Deny)
                )
            })
        })
    }

    pub fn rules(&self) -> impl ExactSizeIterator<Item = &ProjectRule> {
        self.0.iter()
    }

    pub(crate) fn as_slice(&self) -> &[ProjectRule] {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
pub enum ProjectRuleDefinitionError {
    #[error("use a stable lower-case rule identifier, not a name or path")]
    InvalidRuleId,
    #[error("use an exact resource identifier, not a path, wildcard, or URL")]
    InvalidTarget,
    #[error("use an exact destination identifier, not a path, wildcard, or URL")]
    InvalidDestination,
    #[error("use one of the supported protected effects")]
    UnsupportedEffect,
    #[error("project rules may only deny an action or require additional review")]
    UnsupportedRestriction,
    #[error("export and publish require an exact destination; other effects do not accept one")]
    DestinationShape,
}

#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
pub enum ProjectRuleSetError {
    #[error("the draft repeats a rule identifier")]
    DuplicateRuleId { index: usize },
    #[error("the draft repeats the same exact selector")]
    DuplicateSelector { index: usize },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retention_allows_only_additions_and_tightening() {
        use ProjectRuleRestriction::{Deny, RequireReview};
        let rule = |id: &str, target: &str, restriction| {
            let selector =
                ProjectRuleSelector::new(ProjectRuleEffect::Delete, target.parse().unwrap(), None)
                    .unwrap();
            ProjectRule::new(id.parse().unwrap(), selector, restriction)
        };
        let set = |rules| ProjectRuleDraft::new(rules).unwrap();
        let prior = set(vec![rule("keep", "data", RequireReview)]);
        let denied = set(vec![rule("keep", "data", Deny)]);
        let extended = set(vec![
            rule("keep", "data", RequireReview),
            rule("more", "logs", Deny),
        ]);
        assert!(prior.is_retained_by(&prior));
        assert!(prior.is_retained_by(&denied));
        assert!(prior.is_retained_by(&extended));
        assert!(!denied.is_retained_by(&prior));
        assert!(!prior.is_retained_by(&set(Vec::new())));
        assert!(!prior.is_retained_by(&set(vec![rule("keep", "logs", RequireReview)])));
        assert!(prior.is_retained_by(&set(vec![rule("renamed", "data", RequireReview)])));
        assert!(!extended.is_retained_by(&prior));
    }

    #[test]
    fn selector_destination_shape_matches_every_protected_effect() {
        use ProjectRuleEffect::*;
        for (effect, required) in [
            (ReadProtected, false),
            (Write, false),
            (Export, true),
            (Publish, true),
            (Delete, false),
        ] {
            assert_eq!(effect.uses_destination(), required);
            for present in [false, true] {
                let target = "test-target".parse().unwrap();
                let destination = present.then(|| "test-destination".parse().unwrap());
                let result = ProjectRuleSelector::new(effect, target, destination);
                if present == required {
                    assert_eq!(result.unwrap().destination().is_some(), present);
                } else {
                    assert_eq!(
                        result.unwrap_err(),
                        ProjectRuleDefinitionError::DestinationShape
                    );
                }
            }
        }
    }
}
