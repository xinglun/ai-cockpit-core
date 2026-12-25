use crate::verification_environment_prefix_rule::{
    assignment_name_byte, assignment_scan, environment_prefix_count, environment_target_index,
    literal_environment_program,
};

macro_rules! verification_environment_native_expression {
    ($expression:expr) => {
        $expression
    };
}

pub(super) fn verification_environment_prefix_count(args: &[String]) -> usize {
    environment_prefix_count!(
        verification_environment_native_expression,
        args,
        i,
        [],
        [],
        [],
        []
    )
}

pub fn verification_environment_prefixed_target<'a>(
    program: &str,
    args: &'a [String],
) -> Option<(&'a str, &'a [String])> {
    let is_env = literal_environment_program!(program.as_bytes());
    if !is_env {
        return None;
    }
    let count = verification_environment_prefix_count(args);
    let index = environment_target_index!(is_env, count, args.len())?;
    let (target, remaining) = args.get(index..)?.split_first()?;
    Some((target.as_str(), remaining))
}

fn is_environment_assignment(token: &str) -> bool {
    let bytes = token.as_bytes();
    assignment_scan!(
        verification_environment_native_expression,
        bytes,
        i,
        [],
        [],
        [],
        []
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn previous_assignment(token: &str) -> bool {
        let Some((name, value)) = token.split_once('=') else {
            return false;
        };
        !value.is_empty()
            && name.chars().enumerate().all(|(index, character)| {
                character == '_'
                    || character.is_ascii_alphanumeric()
                        && (index > 0 || character.is_ascii_alphabetic())
            })
    }

    #[test]
    fn shared_prefix_matches_previous_assignment_grammar_and_exact_tail() {
        fn check(prefix: &str, depth: usize) {
            assert_eq!(
                is_environment_assignment(prefix),
                previous_assignment(prefix)
            );
            if depth > 0 {
                for character in ['A', 'z', '0', '_', '=', '-', '界', '\0'] {
                    let mut next = prefix.to_owned();
                    next.push(character);
                    check(&next, depth - 1);
                }
            }
        }
        check("", 5);
        let tokens = [
            "A=one",
            "_9==",
            "=x",
            "A=",
            "9=x",
            "界=x",
            "node",
            "helper.js",
            "tail",
            "",
        ];
        for program in ["env", "ENV", "/usr/bin/env", "node"] {
            for first in tokens {
                for second in tokens {
                    for third in tokens {
                        let args = [first.to_owned(), second.to_owned(), third.to_owned()];
                        let count = args
                            .iter()
                            .take_while(|token| previous_assignment(token))
                            .count();
                        let expected = if program == "env" && count > 0 && count < args.len() {
                            Some((args[count].as_str(), &args[count + 1..]))
                        } else {
                            None
                        };
                        assert_eq!(verification_environment_prefix_count(&args), count);
                        assert_eq!(
                            verification_environment_prefixed_target(program, &args),
                            expected
                        );
                    }
                }
            }
            assert_eq!(verification_environment_prefixed_target(program, &[]), None);
        }
    }
}
