pub(super) use cockpit_core::core_source_file_budget::{Level, measure};

#[cfg(test)]
use cockpit_core::core_source_file_budget::BudgetClass;

#[cfg(test)]
mod tests {
    use super::{BudgetClass, Level, measure};

    #[test]
    fn handbook_thresholds_are_bound_to_the_executable_policy() {
        let expected = [
            BudgetClass::Rust,
            BudgetClass::RustTest,
            BudgetClass::Markdown,
            BudgetClass::AgentGuidance,
            BudgetClass::GeneratedReference,
        ]
        .map(|class| class.maximum() / 1024);
        for page in [
            include_str!("../../../../docs/reference/source-file-budget.md"),
            include_str!("../../../../docs/reference/source-file-budget.zh-CN.md"),
            include_str!("../../../../docs/reference/source-file-budget.ja.md"),
        ] {
            let documented = page
                .lines()
                .filter(|line| line.starts_with("| ") && line.ends_with(" KiB |"))
                .filter_map(|line| line.split('|').nth(2))
                .map(|cell| {
                    cell.trim_end_matches(" KiB ")
                        .trim()
                        .parse::<usize>()
                        .expect("documented executable threshold")
                })
                .collect::<Vec<_>>();
            assert_eq!(documented, expected);
        }
    }

    #[test]
    fn class_limits_and_warning_boundaries_are_distinct() {
        for (path, class, max) in [
            (
                &b"crates/core/src/lib.rs"[..],
                BudgetClass::Rust,
                160 * 1024,
            ),
            (
                &b"crates/core/tests/fixture.rs"[..],
                BudgetClass::RustTest,
                192 * 1024,
            ),
            (&b"tests/ci/src/main.rs"[..], BudgetClass::Rust, 160 * 1024),
            (
                &b"docs/reference/what.md"[..],
                BudgetClass::Markdown,
                32 * 1024,
            ),
            (&b"AGENTS.md"[..], BudgetClass::AgentGuidance, 12 * 1024),
            (&b".ai/README.md"[..], BudgetClass::AgentGuidance, 12 * 1024),
            (
                &b"agents/skills/README.md"[..],
                BudgetClass::AgentGuidance,
                12 * 1024,
            ),
            (
                &b"docs/reference/commands.ja.md"[..],
                BudgetClass::GeneratedReference,
                128 * 1024,
            ),
        ] {
            let yellow = (max * 4_usize).div_ceil(5);
            for (bytes, level) in [
                (yellow - 1, Level::Green),
                (yellow, Level::Yellow),
                (max, Level::Yellow),
                (max + 1, Level::Red),
            ] {
                let finding = measure(path, bytes).expect("first-party file");
                assert_eq!(
                    (finding.class, finding.maximum, finding.level),
                    (class, max, level),
                    "{path:?}"
                );
            }
        }
        assert!(measure(b"Cargo.lock", usize::MAX).is_none());
        assert_eq!(
            measure(b"one/commands.ja.md", 128 * 1024)
                .expect("handwritten")
                .level,
            Level::Red
        );
        assert_eq!(
            measure(b"crates/core/src/tests.rs", 160 * 1024 + 1)
                .expect("unit tests")
                .class,
            BudgetClass::RustTest
        );
    }
}
