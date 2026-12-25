use std::io::{self, Write};

#[derive(Clone, Copy)]
pub(crate) enum PerformanceOperation {
    DocumentationAcceptanceCliCalls,
    SourceWorktreeRootGitQueries,
}

impl PerformanceOperation {
    fn reference(self) -> usize {
        match self {
            Self::DocumentationAcceptanceCliCalls => 2,
            Self::SourceWorktreeRootGitQueries => 1,
        }
    }
}

pub(crate) struct ProcessBudget {
    operation: PerformanceOperation,
    calls: usize,
}

impl ProcessBudget {
    pub(crate) fn new(operation: PerformanceOperation) -> Self {
        Self {
            operation,
            calls: 0,
        }
    }

    pub(crate) fn run<T, E>(&mut self, command: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
        let outcome = command();
        if outcome.is_ok() {
            self.calls += 1;
        }
        outcome
    }

    pub(crate) fn finish(self) {
        observe_soft_budget_with_writer(
            self.operation,
            self.calls,
            self.operation.reference(),
            (),
            super::output_language(None),
            io::stderr().lock(),
        );
    }
}

fn observe_soft_budget_with_writer<T, W: Write>(
    operation: PerformanceOperation,
    observed: usize,
    reference: usize,
    result: T,
    language: &str,
    mut writer: W,
) -> T {
    if observed > reference {
        let _ = writeln!(
            writer,
            "{}",
            diagnostic_message(operation, observed, reference, language)
        );
    }
    result
}

fn diagnostic_message(
    operation: PerformanceOperation,
    observed: usize,
    reference: usize,
    language: &str,
) -> String {
    let language = cockpit_protocol::normalize_work_item_outcome_language(language);
    let operation_name = match (language, operation) {
        ("zh", PerformanceOperation::DocumentationAcceptanceCliCalls) => "文档验收 CLI 调用次数",
        ("zh", PerformanceOperation::SourceWorktreeRootGitQueries) => {
            "仓库源工作树根目录 Git 查询次数"
        }
        ("ja", PerformanceOperation::DocumentationAcceptanceCliCalls) => {
            "ドキュメント受け入れ CLI 呼び出し回数"
        }
        ("ja", PerformanceOperation::SourceWorktreeRootGitQueries) => {
            "リポジトリのソース作業ツリー根ディレクトリに対する Git 照会回数"
        }
        (_, PerformanceOperation::DocumentationAcceptanceCliCalls) => {
            "documentation acceptance CLI call count"
        }
        (_, PerformanceOperation::SourceWorktreeRootGitQueries) => {
            "repository source-worktree root Git query count"
        }
    };
    let advice = match language {
        "zh" => format!(
            "可能存在性能问题：{operation_name}；实际值 {observed}，参考值 {reference}。建议 Agent 调查，例如检查是否存在重复调用。"
        ),
        "ja" => format!(
            "性能上の問題がある可能性があります：{operation_name}；実測値 {observed}、基準値 {reference}。Agent は重複呼び出しがないか調査してください。"
        ),
        _ => format!(
            "possible performance issue in {operation_name}: actual {observed}, reference {reference}. Agent should investigate, for example by checking for duplicate calls."
        ),
    };
    format!("local process diagnostic [performance budget] AC-PERF-001: {advice}")
}

#[cfg(test)]
mod tests {
    use super::{PerformanceOperation, diagnostic_message, observe_soft_budget_with_writer};
    use std::io::{self, Write};

    struct RejectWrites;

    impl Write for RejectWrites {
        fn write(&mut self, _buffer: &[u8]) -> io::Result<usize> {
            Err(io::ErrorKind::BrokenPipe.into())
        }

        fn flush(&mut self) -> io::Result<()> {
            Err(io::ErrorKind::BrokenPipe.into())
        }
    }

    #[test]
    fn under_budget_stays_silent_and_preserves_the_result() {
        let mut output = Vec::new();
        let result = observe_soft_budget_with_writer(
            PerformanceOperation::DocumentationAcceptanceCliCalls,
            2,
            2,
            Ok::<_, &str>(17),
            "en",
            &mut output,
        );
        assert_eq!(result, Ok(17));
        assert!(output.is_empty());
    }

    #[test]
    fn over_budget_emits_diagnostic_without_a_manual_enable_flag() {
        let mut output = Vec::new();
        let result = observe_soft_budget_with_writer(
            PerformanceOperation::DocumentationAcceptanceCliCalls,
            3,
            2,
            Ok::<_, &str>(17),
            "zh-CN",
            &mut output,
        );
        assert_eq!(result, Ok(17));
        let diagnostic = String::from_utf8(output).unwrap();
        assert_eq!(
            diagnostic.trim_end(),
            diagnostic_message(
                PerformanceOperation::DocumentationAcceptanceCliCalls,
                3,
                2,
                "zh-CN"
            )
        );
        assert!(crate::no_warnings::warning_diagnostics(&diagnostic).is_empty());
    }

    #[test]
    fn over_budget_diagnostic_ignores_writer_error_and_preserves_the_result() {
        let result = observe_soft_budget_with_writer(
            PerformanceOperation::DocumentationAcceptanceCliCalls,
            3,
            2,
            Ok::<_, &str>(17),
            "ja-JP",
            RejectWrites,
        );
        assert_eq!(result, Ok(17));
    }

    #[test]
    fn diagnostic_localizes_operation_and_agent_guidance_with_stable_code() {
        let cases = [
            (
                "zh-CN",
                "可能存在性能问题：文档验收 CLI 调用次数；实际值 3，参考值 2。建议 Agent 调查，例如检查是否存在重复调用。",
            ),
            (
                "ja-JP",
                "性能上の問題がある可能性があります：ドキュメント受け入れ CLI 呼び出し回数；実測値 3、基準値 2。Agent は重複呼び出しがないか調査してください。",
            ),
            (
                "en-US",
                "possible performance issue in documentation acceptance CLI call count: actual 3, reference 2. Agent should investigate, for example by checking for duplicate calls.",
            ),
            (
                "",
                "possible performance issue in documentation acceptance CLI call count: actual 3, reference 2. Agent should investigate, for example by checking for duplicate calls.",
            ),
            (
                "xx-YY",
                "possible performance issue in documentation acceptance CLI call count: actual 3, reference 2. Agent should investigate, for example by checking for duplicate calls.",
            ),
        ];
        for (locale, expected) in cases {
            let diagnostic = diagnostic_message(
                PerformanceOperation::DocumentationAcceptanceCliCalls,
                3,
                2,
                locale,
            );
            assert_eq!(
                diagnostic,
                format!("local process diagnostic [performance budget] AC-PERF-001: {expected}"),
                "locale {locale:?}"
            );
            assert!(crate::no_warnings::warning_diagnostics(&diagnostic).is_empty());
        }

        for (locale, expected_operation_name) in [
            ("zh-CN", "仓库源工作树根目录 Git 查询次数"),
            (
                "ja-JP",
                "リポジトリのソース作業ツリー根ディレクトリに対する Git 照会回数",
            ),
            ("en-US", "repository source-worktree root Git query count"),
        ] {
            let diagnostic = diagnostic_message(
                PerformanceOperation::SourceWorktreeRootGitQueries,
                2,
                1,
                locale,
            );
            assert!(diagnostic.contains(expected_operation_name), "{locale}");
            assert!(diagnostic.contains("AC-PERF-001"), "{locale}");
            assert!(crate::no_warnings::warning_diagnostics(&diagnostic).is_empty());
        }
    }
}
