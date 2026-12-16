use std::{fmt, str::FromStr};

pub const WORK_ITEM_DELIVERABLE_MAX_LENGTH: usize = "project_operation:".len() + 64;
pub const WORK_ITEM_DELIVERABLE_PATTERN: &str =
    r"^(repository_work|project_operation:[a-z][a-z0-9_-]*(\.[a-z][a-z0-9_-]*)*)$";

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorkItemDeliverable {
    RepositoryWork,
    ProjectOperation(ProjectOperationId),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectOperationId(String);

impl ProjectOperationId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl WorkItemDeliverable {
    pub fn requested_operation(&self) -> Option<&str> {
        match self {
            Self::RepositoryWork => None,
            Self::ProjectOperation(value) => Some(value.as_str()),
        }
    }
}

impl FromStr for WorkItemDeliverable {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        if value == "repository_work" {
            return Ok(Self::RepositoryWork);
        }
        let operation = value.strip_prefix("project_operation:").filter(|id| {
            (1..=64).contains(&id.len())
                && id.split('.').all(|segment| {
                    segment
                        .as_bytes()
                        .first()
                        .is_some_and(u8::is_ascii_lowercase)
                        && segment.bytes().all(|byte| {
                            byte.is_ascii_lowercase()
                                || byte.is_ascii_digit()
                                || matches!(byte, b'_' | b'-')
                        })
                })
        });
        operation
            .map(|id| Self::ProjectOperation(ProjectOperationId(id.into())))
            .ok_or("invalid_deliverable: use repository_work or project_operation:<operation-id>")
    }
}

impl fmt::Display for WorkItemDeliverable {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RepositoryWork => formatter.write_str("repository_work"),
            Self::ProjectOperation(id) => write!(formatter, "project_operation:{}", id.as_str()),
        }
    }
}
