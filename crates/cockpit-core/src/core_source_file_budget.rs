pub const IDENTITY_PATHS: [&str; 2] = crate::file_size_exit_rule::core_identity_paths!();

pub fn is_committed_core_source(mut has_regular_path: impl FnMut(&str) -> bool) -> bool {
    crate::file_size_exit_rule::core_identity_observed!(IDENTITY_PATHS, has_regular_path)
}

pub const fn requires_core_size_policy(baseline_is_core: bool, candidate_is_core: bool) -> bool {
    crate::file_size_exit_rule::retains_core_size_policy!(baseline_is_core, candidate_is_core)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BudgetClass {
    Rust,
    RustTest,
    Markdown,
    AgentGuidance,
    GeneratedReference,
}

impl BudgetClass {
    pub const ALL: [Self; 5] = [
        Self::Rust,
        Self::RustTest,
        Self::Markdown,
        Self::AgentGuidance,
        Self::GeneratedReference,
    ];

    pub fn for_path(path: &[u8]) -> Option<Self> {
        let extension = path.rsplit(|byte| *byte == b'.').next()?;
        if extension.eq_ignore_ascii_case(b"rs") {
            let build_infrastructure = path.starts_with(b"tests/ci/");
            let mut parts = path.split(|byte| *byte == b'/');
            let has_test_directory = parts.any(|part| part == b"tests" || part == b"test_support");
            let unit_test = path.rsplit(|byte| *byte == b'/').next() == Some(b"tests.rs");
            return Some(
                if (!build_infrastructure && has_test_directory) || unit_test {
                    Self::RustTest
                } else {
                    Self::Rust
                },
            );
        }
        if !extension.eq_ignore_ascii_case(b"md") {
            return None;
        }
        if matches!(
            path,
            b"docs/reference/commands.md"
                | b"docs/reference/commands.ja.md"
                | b"docs/reference/commands.zh-CN.md"
        ) {
            Some(Self::GeneratedReference)
        } else if path == b"AGENTS.md" || path.starts_with(b"agents/") || path.starts_with(b".ai/")
        {
            Some(Self::AgentGuidance)
        } else {
            Some(Self::Markdown)
        }
    }

    pub const fn maximum(self) -> usize {
        1024 * match self {
            Self::Rust => 160,
            Self::RustTest => 192,
            Self::Markdown => 32,
            Self::AgentGuidance => 12,
            Self::GeneratedReference => 128,
        }
    }

    pub fn limits(self) -> crate::file_size_policy::FileSizeLimits {
        let maximum = self.maximum();
        let warning = (maximum * 4).div_ceil(5);
        crate::file_size_policy::FileSizeLimits::new(warning as u64, maximum as u64)
            .expect("valid core budgets")
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Rust => "production Rust",
            Self::RustTest => "Rust test",
            Self::Markdown => "authored Markdown",
            Self::AgentGuidance => "Agent guidance",
            Self::GeneratedReference => "generated command reference",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Green,
    Yellow,
    Red,
}

pub struct FileBudget {
    pub class: BudgetClass,
    pub maximum: usize,
    pub green_max: usize,
    pub level: Level,
}

pub fn measure(path: &[u8], bytes: usize) -> Option<FileBudget> {
    let class = BudgetClass::for_path(path)?;
    let maximum = class.maximum();
    use crate::file_size_policy::{FileSizeDisposition, FileSizeRedAction};
    let policy = class.limits();
    let level = match policy.classify(bytes as u64, None, FileSizeRedAction::Block) {
        FileSizeDisposition::Green => Level::Green,
        FileSizeDisposition::Yellow => Level::Yellow,
        _ => Level::Red,
    };
    Some(FileBudget {
        class,
        maximum,
        green_max: policy.green_max() as usize,
        level,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn committed_core_identity_observes_exact_paths_in_order() {
        for first in [false, true] {
            for second in [false, true] {
                let mut observed = Vec::new();
                let actual = is_committed_core_source(|path| {
                    observed.push(path.to_owned());
                    match path {
                        "crates/cockpit-cli/Cargo.toml" => first,
                        "crates/cockpit-verification/Cargo.toml" => second,
                        _ => panic!("unexpected committed identity path: {path}"),
                    }
                });
                assert_eq!(actual, first && second);
                let expected = if first {
                    &IDENTITY_PATHS[..]
                } else {
                    &IDENTITY_PATHS[..1]
                };
                assert_eq!(observed, expected);
            }
        }
    }
}
