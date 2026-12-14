#[derive(Clone, Copy, PartialEq, Eq)]
enum Quote {
    None,
    Single,
    Double,
}

pub fn direct_launch_tokens(input: &str) -> Result<Vec<String>, String> {
    let input = input.trim();
    if input.is_empty() || input.contains(['\n', '\r']) {
        return Err("workflow run must contain exactly one native command".into());
    }
    let mut quote = Quote::None;
    let mut words = Vec::new();
    let mut token = String::new();
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        match (quote, ch) {
            (Quote::None, '\'') => quote = Quote::Single,
            (Quote::None, '"') => quote = Quote::Double,
            (Quote::Single, '\'') | (Quote::Double, '"') => quote = Quote::None,
            (Quote::None, ' ' | '\t') => {
                if !token.is_empty() {
                    words.push(std::mem::take(&mut token));
                }
            }
            (Quote::None, '&')
                if words.is_empty() && token.is_empty() && chars.peek() == Some(&' ') =>
            {
                words.push("&".into());
            }
            (
                Quote::None,
                ';' | '&' | '|' | '>' | '<' | '(' | ')' | '#' | '\\' | '!' | '{' | '}' | '*' | '?'
                | '[' | ']',
            ) => {
                return Err(
                    "shell control or pattern expansion is not a native workflow launch".into(),
                );
            }
            (_, '`') if quote != Quote::Single => {
                return Err("workflow command substitution is not permitted".into());
            }
            (_, '$') if quote != Quote::Single && chars.peek() == Some(&'(') => {
                return Err("workflow command substitution is not permitted".into());
            }
            (_, '$')
                if chars.peek() == Some(&'{')
                    && (quote != Quote::Single || chars.clone().nth(1) == Some('{')) =>
            {
                chars.next();
                if chars.peek() != Some(&'{') {
                    let mut variable = String::new();
                    for next in chars.by_ref() {
                        if next == '}' {
                            break;
                        }
                        variable.push(next);
                        if variable.len() > 32 {
                            return Err("shell parameter expansion is not permitted".into());
                        }
                    }
                    if quote != Quote::Double
                        || !matches!(variable.as_str(), "GITHUB_RUN_ID" | "GITHUB_RUN_ATTEMPT")
                    {
                        return Err("shell parameter expansion is not permitted".into());
                    }
                    token.push_str("${");
                    token.push_str(&variable);
                    token.push('}');
                    continue;
                }
                chars.next();
                let mut selector = String::new();
                loop {
                    let ch = chars.next().ok_or("unclosed workflow expression")?;
                    if ch == '}' {
                        if chars.next() != Some('}') {
                            return Err("workflow expression must end with two braces".into());
                        }
                        break;
                    }
                    selector.push(ch);
                }
                let name = selector.trim();
                if !matches!(
                    name,
                    "matrix.target" | "matrix.helper_binary" | "matrix.helper_artifact"
                ) {
                    return Err("only registered platform selectors may appear in command text; bind other data as environment values".into());
                }
                token.push_str("${{");
                token.push_str(name);
                token.push_str("}}");
            }
            (_, '$') if quote == Quote::None => {
                return Err("workflow variable must be quoted as one argument".into());
            }
            (_, '\\') if quote == Quote::Double => {
                return Err("escaped command text is not a native workflow launch".into());
            }
            _ => token.push(ch),
        }
    }
    if quote != Quote::None {
        return Err("unclosed native command quoting".into());
    }
    if !token.is_empty() {
        words.push(token);
    }
    if words
        .first()
        .is_some_and(|word| matches!(word.as_str(), "&" | "exec"))
    {
        words.remove(0);
    }
    if words.is_empty() {
        return Err("missing native executable".into());
    }
    Ok(words)
}

pub(crate) fn validate_direct_launch(input: &str) -> Result<(), String> {
    let words = direct_launch_tokens(input)?;
    let (program, args) = words.split_first().ok_or("missing native executable")?;
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let registered = match program.as_str() {
        "cargo" => return cargo(&args),
        "rustc" => {
            !args.is_empty()
                && !args
                    .iter()
                    .any(|arg| arg.starts_with('@') || arg.starts_with("-Z"))
        }
        "$AUDIT_RUNTIME" => args == ["__provision-dependency-audit"],
        "$CI_MAC_REVISION_BINDER" => args == ["--mac-workspace"],
        "$CI_QUALITY_REVISION_BINDER" => args == ["--quality"],
        "$RUNNER_TEMP/ci-route-tools/debug/cockpit-ci-revision-binding" => {
            args == ["--record-tested-impact"]
        }
        "$RUNNER_TEMP/platform-tools/debug/cockpit-ci-revision-binding" => {
            args == ["--select-platform-impact"] || args == ["--reject-missing-platform-impact"]
        }
        "$CI_MAC_WARNING_RUNNER"
        | "$env:RUNNER_TEMP/windows-ci-build/debug/cockpit-ci-build-warning-runner.exe" => {
            if let ["check-command", "--", "cargo", command @ ..] = args.as_slice() {
                return cargo(command);
            }
            if program
                == "$env:RUNNER_TEMP/windows-ci-build/debug/cockpit-ci-build-warning-runner.exe"
                && let ["check-command", "--require-test-result", "--", command @ ..] =
                    args.as_slice()
            {
                return crate::workflow_structure::WINDOWS_REPOSITORY_LIBRARY_SHARDS
                    .iter()
                    .any(|(_, shard)| shard.split_ascii_whitespace().eq(command.iter().copied()))
                    .then_some(())
                    .ok_or_else(|| "unregistered guarded Windows repository-library shard".into());
            }
            matches!(args.as_slice(), ["check-macos-scanner", _])
        }
        "$RELEASE_CLOSE_DEADLINE"
        | "$RUNNER_TEMP/release-close-deadline-fallback/release/cockpit-ci-release-close-deadline"
        | "$RUNNER_TEMP/release-close-deadline-preflight/release/cockpit-ci-release-close-deadline" =>
        {
            if let ["900", "--", "cargo", command @ ..] = args.as_slice() {
                return cargo(command);
            }
            false
        }
        "$RUNNER_TEMP/ci-release-diagnostics.exe" => {
            matches!(args.as_slice(), ["release-failure", keys @ ..] if !keys.is_empty() && keys.len() <= 16 && keys.iter().all(|key| key.len() <= 96 && key.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')))
        }
        "target/release/ai-cockpit" if args.first() == Some(&"__no-warnings") => {
            if let ["__no-warnings", "--", "cargo", command @ ..] = args.as_slice() {
                return cargo(command);
            }
            false
        }
        "$DEVELOPMENT_DISPATCHER"
        | "$GITHUB_WORKSPACE/$IMPACT_RUNTIME"
        | "$ROUTE_SELECTOR_CONTROL"
        | "$RUNNER_TEMP/ci-route-tools/debug/cockpit-ci-select-route"
        | "$RUNNER_TEMP/ci-workflow-tools"
        | "$RUNNER_TEMP/release-close-writer/release/.cockpit-ci-release-close.staged"
        | "$RUNNER_TEMP/release-close-writer/release/cockpit-ci-release-close"
        | "$RUNNER_TEMP/release-handoff-driver/release/cockpit-ci-verify-release-helper"
        | "$RUNNER_TEMP/release-intel-driver/release/cockpit-ci-release-close"
        | "$RUNNER_TEMP/release-public-driver/release/cockpit-ci-release-close"
        | "$RUNNER_TEMP/release-public-driver/release/cockpit-ci-verify-release-helper"
        | "$RUNNER_TEMP/release-version-evidence-writer/release/cockpit-ci-release-close"
        | "$RUNNER_TEMP/staged-release-driver/debug/cockpit-ci-verify-release-helper"
        | "$env:RUNNER_TEMP/windows-ci-build/debug/cockpit-ci-revision-binding.exe"
        | "$env:RUNNER_TEMP/windows-ci-build/debug/cockpit-windows-suite-aggregate.exe"
        | "./.dependency-audit-build"
        | "./tools/cockpit-release.exe"
        | "target/release-helper-build/release-helper/${{matrix.helper_binary}}"
        | "target/release/ai-cockpit"
        | "target/release/cockpit-release"
        | "target/release/cockpit-runtime-shadow-policy"
        | "target/x86_64-unknown-linux-gnu/release/cockpit-release"
        | "tools/${{matrix.helper_binary}}"
        | "tools/cockpit-release" => true,
        _ => false,
    };
    if registered {
        Ok(())
    } else {
        Err(format!(
            "unregistered native executable or invocation: {program}"
        ))
    }
}

fn cargo(args: &[&str]) -> Result<(), String> {
    let command_ok = matches!(
        args.first(),
        Some(&("audit" | "build" | "check" | "clippy" | "fetch" | "fmt" | "run" | "test"))
    );
    if args.first() == Some(&"test")
        && !args
            .iter()
            .take_while(|arg| **arg != "--")
            .any(|arg| *arg == "--locked")
    {
        return Err("Cargo test requires --locked before the test argument separator".into());
    }
    let config_override = args
        .iter()
        .take_while(|arg| **arg != "--")
        .any(|arg| *arg == "--config" || arg.starts_with("--config=") || arg.starts_with("-Z"));
    if command_ok && !config_override {
        Ok(())
    } else {
        Err("Cargo launch must use a registered subcommand without toolchain overrides".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hosted_tested_impact_registers_only_the_reviewed_native_mode() {
        let program = r#""$RUNNER_TEMP/ci-route-tools/debug/cockpit-ci-revision-binding""#;
        let valid = format!("{program} --record-tested-impact");
        assert_eq!(validate_direct_launch(&valid), Ok(()));
        for invalid in [
            program.to_owned(),
            format!("{program} --quality"),
            format!("{program} --record-tested-impact --quality"),
            valid.replace("ci-route-tools", "other-tools"),
            format!("{valid} ; cargo test"),
        ] {
            assert!(validate_direct_launch(&invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn guarded_windows_native_launch_only_admits_the_exact_two_repository_shards() {
        let runner =
            r#"& "$env:RUNNER_TEMP/windows-ci-build/debug/cockpit-ci-build-warning-runner.exe""#;
        for (_, command) in crate::workflow_structure::WINDOWS_REPOSITORY_LIBRARY_SHARDS {
            let valid = format!("{runner} check-command --require-test-result -- {command}");
            assert_eq!(validate_direct_launch(&valid), Ok(()));
            assert!(validate_direct_launch(&valid.replace("lifecycle::", "wrong::")).is_err());
            assert!(
                validate_direct_launch(&valid.replace(runner, r#""$CI_MAC_WARNING_RUNNER""#))
                    .is_err()
            );
        }
    }

    #[test]
    fn only_single_rust_or_native_tool_launch_grammar() {
        for launch in [
            "cargo build --locked --manifest-path \"$GITHUB_WORKSPACE/test project/Cargo.toml\"",
            "exec \"$CI_QUALITY_REVISION_BINDER\" --quality",
            "& \"$env:RUNNER_TEMP/native-tool.exe\" check-command -- cargo test --locked",
            "tools/${{ matrix.helper_binary }} verify-build-source --target \"${{ matrix.target }}\"",
            "target/release/ai-cockpit help \"literal ;|&\"",
        ] {
            assert!(direct_launch_tokens(launch).is_ok(), "{launch}");
        }
    }
    #[test]
    fn refuses_active_shell_expansion_without_rejecting_literal_data() {
        for bad in [
            "cargo test; python3 -V",
            "cargo test && python3 -V",
            "cargo test\npython3 -V",
            "cargo test \"$(python3 -V)\"",
            "cargo test `python3 -V`",
            "cargo test > artifact",
            "cargo test --target ${{ github.event.inputs.target }}",
            "cargo test --target '${{ github.event.inputs.target }}'",
            "cargo run $UNQUOTED",
            "cargo run \"${UNREGISTERED}\"",
        ] {
            assert!(direct_launch_tokens(bad).is_err(), "{bad}");
        }
        assert_eq!(
            direct_launch_tokens("cargo test 'literal $(text)'").unwrap()[2],
            "literal $(text)"
        );
    }
}
