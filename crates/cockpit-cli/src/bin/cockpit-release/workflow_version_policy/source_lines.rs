#[derive(Clone, Copy)]

pub(super) enum LinePattern {
    Contains(&'static str),
    Any(&'static [&'static str]),
    Exact(&'static str),
    Prefix(&'static str),
    PrefixThenSpace(&'static str),
    SuffixThenSpace(&'static str),
    TrimmedExact(&'static str),
    TrimmedPrefix(&'static str),
    Value(&'static str, &'static str),
    ValueThenSpace(&'static str, &'static str),
    Ordered(&'static str, &'static [&'static str]),
    MovingScalarAction,
    ShellBootstrap,
    HelperRebuild,
    Aggregate,
    GovernanceBinding,
    EscapedDispatchReinference,
}

impl LinePattern {
    pub(super) fn matches(&self, line: &str) -> bool {
        match *self {
            Self::Contains(text) => line.contains(text),
            Self::Any(texts) => texts.iter().any(|text| line.contains(text)),
            Self::Exact(text) => line == text,
            Self::Prefix(text) => line.starts_with(text),
            Self::PrefixThenSpace(text) => line
                .strip_prefix(text)
                .is_some_and(|rest| rest.trim().is_empty()),
            Self::SuffixThenSpace(text) => line.trim_end().ends_with(text),
            Self::TrimmedExact(text) => line.trim() == text,
            Self::TrimmedPrefix(text) => line.trim_start().starts_with(text),
            Self::Value(key, value) => values_after(line, key).any(|rest| rest.starts_with(value)),
            Self::ValueThenSpace(key, value) => {
                values_after(line, key).any(|rest| rest.trim_end() == value)
            }
            Self::Ordered(first, alternatives) => {
                after(line, first).any(|rest| alternatives.iter().any(|next| rest.contains(next)))
            }
            Self::MovingScalarAction => moving_scalar_action(line),
            Self::ShellBootstrap => after(line, "curl").any(|rest| {
                rest.split_once('|').is_some_and(|(body, shell)| {
                    body.strip_prefix(char::is_whitespace)
                        .is_some_and(|argument| !argument.is_empty())
                        && ["sh", "bash"]
                            .iter()
                            .any(|name| shell.trim_start().starts_with(name))
                })
            }),
            Self::HelperRebuild => after(line, "cargo run ").any(|rest| {
                rest.starts_with("--locked --package cockpit-release")
                    || rest.contains("--bin cockpit-release")
            }),
            Self::Aggregate => {
                [
                    "cockpit-release -- checksums",
                    "cockpit-ci-verify-release-helper -- aggregate-release-candidate",
                ]
                .iter()
                .any(|text| line.contains(text))
                    || after(line, "COCKPIT_RELEASE_BIN").any(|rest| rest.contains(" aggregate"))
            }
            Self::GovernanceBinding => after(line, "release-governance-binding")
                .any(|rest| skip_char(rest).is_some_and(|tail| tail.starts_with("json"))),
            Self::EscapedDispatchReinference => escaped_dispatch_reinference(line),
        }
    }
}

pub(super) fn source_lines(source: &str) -> impl Iterator<Item = &str> {
    source
        .strip_prefix('\u{feff}')
        .unwrap_or(source)
        .split_terminator('\n')
}

fn after<'a, 'b>(line: &'a str, marker: &'b str) -> impl Iterator<Item = &'a str> + use<'a, 'b> {
    line.match_indices(marker)
        .map(move |(index, _)| &line[index + marker.len()..])
}

fn values_after<'a, 'b>(
    line: &'a str,
    key: &'b str,
) -> impl Iterator<Item = &'a str> + use<'a, 'b> {
    after(line, key).map(str::trim_start)
}

fn skip_char(text: &str) -> Option<&str> {
    let mut chars = text.chars();
    chars.next()?;
    Some(chars.as_str())
}

fn moving_scalar_action(line: &str) -> bool {
    let Some(body) = line.trim_start().strip_prefix("uses:") else {
        return false;
    };
    let before_comment = body.split('#').next().unwrap_or_default();
    before_comment.match_indices('@').any(|(index, _)| {
        if index == 0 {
            return false;
        }
        let version = &body[index + 1..];
        let reference = version
            .split(char::is_whitespace)
            .next()
            .unwrap_or_default();
        matches!(reference, "stable" | "main" | "master")
            || matches!(reference.as_bytes(), [b'v', b'0'..=b'9'])
    })
}

fn escaped_dispatch_reinference(line: &str) -> bool {
    after(line, "github\\").any(|rest| {
        let input = skip_char(rest)
            .and_then(|text| text.strip_prefix("event\\"))
            .and_then(skip_char)
            .and_then(|text| text.strip_prefix("inputs\\"))
            .and_then(skip_char);
        input.is_some_and(|input| {
            [
                "publish_existing_tag",
                "post_release_acceptance",
                "close_only",
            ]
            .iter()
            .filter_map(|name| input.strip_prefix(name))
            .any(|tail| after(tail, "needs\\").any(|value| !value.is_empty()))
        })
    })
}

pub(super) fn action_reference(line: &str) -> Option<&str> {
    let (action, tail) = line
        .trim_start()
        .strip_prefix('-')?
        .trim_start()
        .strip_prefix("uses:")?
        .split_once('@')?;
    let reference = tail.split(char::is_whitespace).next()?;
    (!action.is_empty() && !reference.is_empty()).then_some(reference)
}
