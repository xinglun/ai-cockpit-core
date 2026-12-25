pub mod review_cases;

use cockpit_core::governance::project_rule_draft::{
    ProjectRule, ProjectRuleDefinitionError, ProjectRuleDraft, ProjectRuleSelector,
    ProjectRuleSetError,
};
use serde::Deserialize;
use thiserror::Error;

pub const PROJECT_RULE_DRAFT_PATH: &str = ".ai/governance/rules.toml";
pub(super) const MAX_DRAFT_BYTES: usize = 64 * 1024;
const MAX_DRAFT_RULES: usize = 512;
const DRAFT_SCHEMA_VERSION: u32 = 1;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DraftConfig {
    schema_version: u32,
    rules: Vec<RuleConfig>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RuleConfig {
    id: String,
    effect: String,
    target: String,
    destination: Option<String>,
    restriction: String,
}

impl RuleConfig {
    fn into_rule(self) -> Result<ProjectRule, ProjectRuleDefinitionError> {
        let selector = ProjectRuleSelector::new(
            self.effect.parse()?,
            self.target.parse()?,
            self.destination.as_deref().map(str::parse).transpose()?,
        )?;
        Ok(ProjectRule::new(
            self.id.parse()?,
            selector,
            self.restriction.parse()?,
        ))
    }
}

#[derive(Clone, Debug, Eq, Error, PartialEq)]
pub enum ProjectRuleDraftError {
    #[error("project rule draft exceeds the {limit}-byte limit")]
    TooLarge { limit: usize },
    #[error("project rule draft must be valid UTF-8")]
    NonUtf8,
    #[error(
        "invalid project rule TOML near byte {byte}; check the field names, types, and duplicate keys"
    )]
    InvalidToml { byte: usize },
    #[error("unsupported project rule draft schema version")]
    SchemaVersion,
    #[error("project rule draft exceeds the {limit}-rule limit")]
    TooManyRules { limit: usize },
    #[error("invalid declaration {position}: {reason}")]
    Rule {
        position: usize,
        reason: ProjectRuleDefinitionError,
    },
    #[error("duplicate rule identifier at declaration {position}")]
    DuplicateRuleId { position: usize },
    #[error("duplicate effect, target, and destination at declaration {position}")]
    DuplicateSelector { position: usize },
}

impl ProjectRuleDraftError {
    pub const fn code(&self) -> &'static str {
        match self {
            Self::TooLarge { .. } => "draft_too_large",
            Self::NonUtf8 => "draft_not_utf8",
            Self::InvalidToml { .. } => "invalid_draft_toml",
            Self::SchemaVersion => "unsupported_draft_schema",
            Self::TooManyRules { .. } => "too_many_draft_rules",
            Self::Rule { .. } => "invalid_rule",
            Self::DuplicateRuleId { .. } => "duplicate_rule_id",
            Self::DuplicateSelector { .. } => "duplicate_selector",
        }
    }
}

pub fn parse_project_rule_draft(bytes: &[u8]) -> Result<ProjectRuleDraft, ProjectRuleDraftError> {
    let config: DraftConfig = decode_draft_config(bytes)?;
    if config.schema_version != DRAFT_SCHEMA_VERSION {
        return Err(ProjectRuleDraftError::SchemaVersion);
    }
    decode_rules(config.rules)
}

fn decode_draft_config<T: serde::de::DeserializeOwned>(
    bytes: &[u8],
) -> Result<T, ProjectRuleDraftError> {
    if bytes.len() > MAX_DRAFT_BYTES {
        return Err(ProjectRuleDraftError::TooLarge {
            limit: MAX_DRAFT_BYTES,
        });
    }
    let text = std::str::from_utf8(bytes).map_err(|_| ProjectRuleDraftError::NonUtf8)?;
    toml::from_str(text).map_err(|error| ProjectRuleDraftError::InvalidToml {
        byte: error.span().map_or(0, |span| span.start),
    })
}

fn decode_rules(config: Vec<RuleConfig>) -> Result<ProjectRuleDraft, ProjectRuleDraftError> {
    if config.len() > MAX_DRAFT_RULES {
        return Err(ProjectRuleDraftError::TooManyRules {
            limit: MAX_DRAFT_RULES,
        });
    }
    let rules = config
        .into_iter()
        .enumerate()
        .map(|(index, rule)| {
            rule.into_rule()
                .map_err(|reason| ProjectRuleDraftError::Rule {
                    position: index + 1,
                    reason,
                })
        })
        .collect::<Result<_, _>>()?;
    ProjectRuleDraft::new(rules).map_err(|error| match error {
        ProjectRuleSetError::DuplicateRuleId { index } => ProjectRuleDraftError::DuplicateRuleId {
            position: index + 1,
        },
        ProjectRuleSetError::DuplicateSelector { index } => {
            ProjectRuleDraftError::DuplicateSelector {
                position: index + 1,
            }
        }
    })
}
