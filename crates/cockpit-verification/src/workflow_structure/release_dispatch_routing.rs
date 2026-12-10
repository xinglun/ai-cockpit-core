use super::{Node, parse};

const MODE_INPUTS: [&str; 3] = [
    "publish_existing_tag",
    "post_release_acceptance",
    "close_only",
];

pub fn validate_release_dispatch_routing(source: &str) -> Result<(), String> {
    let workflow = parse(source)?;
    let jobs = workflow
        .map()?
        .get("jobs")
        .ok_or("release jobs are missing")?
        .map()?;
    for (name, job) in jobs {
        if name == "release_input_preflight" {
            continue;
        }
        let job = job.map()?;
        reject_raw_condition(job.get("if"), &format!("{name}.if"))?;
        if let Some(steps) = job.get("steps") {
            for (index, step) in steps.seq()?.iter().enumerate() {
                reject_raw_condition(
                    step.map()?.get("if"),
                    &format!("{name}.steps[{}].if", index + 1),
                )?;
            }
        }
    }
    Ok(())
}

fn reject_raw_condition(node: Option<&Node<'_>>, field: &str) -> Result<(), String> {
    let Some(node) = node else {
        return Ok(());
    };
    let detail = match raw_mode_input(node.scalar()?) {
        Some(RawModeAccess::Known(input)) => format!("reads {input}"),
        Some(RawModeAccess::Unresolved(ancestor)) => {
            format!("reads {} without a statically named key", ancestor.label())
        }
        None => return Ok(()),
    };
    Err(format!(
        "downstream release jobs must not re-infer mode from raw dispatch flags: {field} {detail}"
    ))
}

#[derive(Debug, PartialEq, Eq)]
enum RawModeAccess {
    Known(&'static str),
    Unresolved(RawAncestry),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RawAncestry {
    GitHub,
    Event,
    Inputs,
}

impl RawAncestry {
    fn label(self) -> &'static str {
        match self {
            Self::GitHub => "github",
            Self::Event => "github.event",
            Self::Inputs => "raw dispatch inputs",
        }
    }

    fn access(mut self, mut tail: &[Token<'_>]) -> Option<RawModeAccess> {
        loop {
            let Some((key, rest)) = property(tail) else {
                return Some(RawModeAccess::Unresolved(self));
            };
            self = match self {
                Self::GitHub if key.eq_ignore_ascii_case("event") => Self::Event,
                Self::Event if key.eq_ignore_ascii_case("inputs") => Self::Inputs,
                Self::Inputs => {
                    return MODE_INPUTS
                        .into_iter()
                        .find(|input| input.eq_ignore_ascii_case(key))
                        .map(RawModeAccess::Known);
                }
                _ => return None,
            };
            tail = rest;
        }
    }
}

enum Token<'a> {
    Identifier(&'a str),
    Quoted(&'a str),
    Dot,
    Open,
    Close,
    Other,
}

fn tokens(mut condition: &str) -> impl Iterator<Item = Token<'_>> {
    std::iter::from_fn(move || {
        condition = condition.trim_start();
        let trimmed = condition;
        let mut chars = trimmed.chars();
        let first = chars.next()?;
        condition = chars.as_str();
        Some(match first {
            '.' => Token::Dot,
            '[' => Token::Open,
            ']' => Token::Close,
            '\'' => {
                let quoted = condition;
                loop {
                    let Some((_, tail)) = condition.split_once('\'') else {
                        condition = "";
                        break Token::Other;
                    };
                    condition = tail;
                    if let Some(rest) = condition.strip_prefix('\'') {
                        condition = rest;
                    } else {
                        break Token::Quoted(&quoted[..quoted.len() - tail.len() - 1]);
                    }
                }
            }
            ch if identifier(ch) => {
                let end = condition
                    .find(|ch| !identifier(ch))
                    .unwrap_or(condition.len());
                let length = end + first.len_utf8();
                condition = &trimmed[length..];
                Token::Identifier(&trimmed[..length])
            }
            _ => Token::Other,
        })
    })
}

fn identifier(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_' || ch == '-'
}

fn property<'a, 'b>(tail: &'b [Token<'a>]) -> Option<(&'a str, &'b [Token<'a>])> {
    match tail {
        [Token::Dot, Token::Identifier(key), rest @ ..]
        | [Token::Open, Token::Quoted(key), Token::Close, rest @ ..] => Some((key, rest)),
        _ => None,
    }
}

fn raw_mode_input(condition: &str) -> Option<RawModeAccess> {
    let tokens: Vec<_> = tokens(condition).collect();
    for (index, token) in tokens.iter().enumerate() {
        let Token::Identifier(context) = token else {
            continue;
        };
        if index > 0 && matches!(tokens[index - 1], Token::Dot) {
            continue;
        }
        let ancestry = if context.eq_ignore_ascii_case("inputs") {
            Some(RawAncestry::Inputs)
        } else if context.eq_ignore_ascii_case("github") {
            Some(RawAncestry::GitHub)
        } else {
            None
        };
        if let Some(access) = ancestry.and_then(|root| root.access(&tokens[index + 1..])) {
            return Some(access);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_only_direct_mode_properties_and_not_string_data() {
        for (expression, input) in [
            ("github.event.inputs.close_only", "close_only"),
            (
                "needs.preflight.result == 'success' && inputs.close_only",
                "close_only",
            ),
            (
                "${{ GitHub ['EVENT'].INPUTS [ 'POST_RELEASE_ACCEPTANCE' ] }}",
                "post_release_acceptance",
            ),
            (
                "contains(fromJSON(github['event']['inputs']['publish_existing_tag']), 'value')",
                "publish_existing_tag",
            ),
        ] {
            assert_eq!(
                raw_mode_input(expression),
                Some(RawModeAccess::Known(input)),
                "{expression}"
            );
        }
        for (expression, ancestor) in [
            ("inputs", RawAncestry::Inputs),
            ("toJSON(github.event.inputs) == 'x'", RawAncestry::Inputs),
            (
                "github['event']['inputs'][format('{0}', 'close_only')]",
                RawAncestry::Inputs,
            ),
            ("inputs[matrix.mode]", RawAncestry::Inputs),
            ("github.event.inputs.*", RawAncestry::Inputs),
            ("toJSON(github)", RawAncestry::GitHub),
            (
                "github[format('{0}', 'event')].inputs.close_only",
                RawAncestry::GitHub,
            ),
            ("github.*", RawAncestry::GitHub),
            ("toJSON(github.event)", RawAncestry::Event),
            ("github['event'][matrix.key].close_only", RawAncestry::Event),
            ("github.event.*", RawAncestry::Event),
        ] {
            assert_eq!(
                raw_mode_input(expression),
                Some(RawModeAccess::Unresolved(ancestor)),
                "{expression}"
            );
        }
        for expression in [
            "needs.release_input_preflight.outputs.close_only",
            "github.ref",
            "github['actor']",
            "github.event.repository",
            "github['event']['repository']['private']",
            "toJSON(github.event.repository)",
            "contains('toJSON(github.event)', 'not access')",
            "inputs['to_tag'] != ''",
            "github.event.inputs.to_tag != ''",
            "github.event.inputs.close_only_preview",
            "github.event.inputs['post_release_acceptance_more']",
            "not_inputs.close_only",
            "some.inputs.close_only",
            "contains('quoted ''github.event.inputs.close_only'' content', 'v')",
        ] {
            assert_eq!(raw_mode_input(expression), None, "{expression}");
        }
    }

    #[test]
    fn preserves_initial_dispatch_and_parses_only_downstream_job_and_step_conditions() {
        let allowed = r#"
on:
  workflow_dispatch:
    inputs:
      close_only: {type: boolean}
jobs:
  release_input_preflight:
    steps:
      - env: {REQUEST: "${{ github.event.inputs.close_only }}"}
        run: native-helper
  package:
    if: needs.release_input_preflight.outputs.close_only
    steps:
      - if: contains('inputs.close_only', 'label')
        run: native-helper
"#;
        assert_eq!(validate_release_dispatch_routing(allowed), Ok(()));
        let changed = allowed.replace(
            "contains('inputs.close_only', 'label')",
            "needs.release_input_preflight.outputs.close_only || github.event.inputs['close_only']",
        );
        assert_eq!(
            validate_release_dispatch_routing(&changed),
            Err("downstream release jobs must not re-infer mode from raw dispatch flags: package.steps[1].if reads close_only".to_owned())
        );
    }
}
