#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Effect {
    ReadsState,
    WritesDerivedData,
    ChangesState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Argument {
    Flag(&'static str),
    Repository,
    WorkItem,
}

pub(crate) struct Operation {
    pub(crate) name: &'static str,
    pub(crate) command: &'static [&'static str],
    pub(crate) arguments: &'static [Argument],
    pub(crate) effect: Effect,
}

impl Operation {
    pub(crate) fn invocation(&self, repository: &str, work_item: &str) -> Vec<String> {
        let mut invocation: Vec<String> = self.command.iter().map(ToString::to_string).collect();
        for argument in self.arguments {
            match argument {
                Argument::Flag(flag) => invocation.push((*flag).to_owned()),
                Argument::Repository => {
                    invocation.extend(["--repo".to_owned(), repository.to_owned()]);
                }
                Argument::WorkItem => {
                    invocation.extend(["--id".to_owned(), work_item.to_owned()]);
                }
            }
        }
        invocation
    }
}

const fn operation(
    name: &'static str,
    command: &'static [&'static str],
    arguments: &'static [Argument],
    effect: Effect,
) -> Operation {
    Operation {
        name,
        command,
        arguments,
        effect,
    }
}

use Argument::{Flag, Repository, WorkItem};

pub(crate) const OPERATIONS: [Operation; 9] = [
    operation("status", &["status"], &[Repository], Effect::ReadsState),
    operation(
        "aggregate_work_item_status",
        &["work-item", "status"],
        &[Repository, Flag("--all"), Flag("--json")],
        Effect::ReadsState,
    ),
    operation(
        "archived_work_item_status",
        &["work-item", "status"],
        &[Repository, WorkItem, Flag("--json")],
        Effect::ReadsState,
    ),
    operation(
        "knowledge_query",
        &["knowledge", "query"],
        &[Repository],
        Effect::WritesDerivedData,
    ),
    operation(
        "audit_query",
        &["audit", "query"],
        &[Repository],
        Effect::ReadsState,
    ),
    operation(
        "audit_export",
        &["audit", "export"],
        &[Repository],
        Effect::ReadsState,
    ),
    operation(
        "outcome_rendering",
        &["work-item", "outcome"],
        &[Repository, WorkItem],
        Effect::ReadsState,
    ),
    operation(
        "archive",
        &["archive"],
        &[Repository, WorkItem],
        Effect::ChangesState,
    ),
    operation("diagnose", &["diagnose"], &[Repository], Effect::ReadsState),
];
