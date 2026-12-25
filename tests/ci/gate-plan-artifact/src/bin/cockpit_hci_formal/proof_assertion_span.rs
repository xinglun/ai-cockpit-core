use super::ProofRegistration;
use anyhow::Result;

use crate::formal_proof_inventory::{AssertionSpan, exact_registered_assertion};

fn expected_assertion<'a>(
    source: &'a str,
    cfg: &str,
    proof: &ProofRegistration,
) -> Result<AssertionSpan<'a>> {
    exact_registered_assertion(source, cfg, proof.negative, proof.assertion)
        .map_err(anyhow::Error::msg)
}

fn location(line: &str) -> Option<(bool, &str, usize, usize)> {
    let line = line.trim();
    let (primary, line) = match line.strip_prefix("--> ") {
        Some(line) => (true, line),
        None => (false, line.strip_prefix("::: ")?),
    };
    let (rest, column) = line.rsplit_once(':')?;
    let (path, line) = rest.rsplit_once(':')?;
    Some((primary, path, line.parse().ok()?, column.parse().ok()?))
}

pub(super) fn matches(
    diagnostic: &str,
    source: &str,
    cfg: &str,
    proof: &ProofRegistration,
) -> bool {
    let Ok(expected) = expected_assertion(source, cfg, proof) else {
        return false;
    };
    let mut errors = diagnostic
        .lines()
        .enumerate()
        .filter(|(_, line)| *line == "error: assertion failed");
    let Some((index, _)) = errors.next() else {
        return false;
    };
    if errors.next().is_some() {
        return false;
    }
    let block: Vec<_> = diagnostic
        .lines()
        .skip(index + 1)
        .take_while(|line| {
            !["error:", "warning:", "note:", "help:"]
                .iter()
                .any(|prefix| line.starts_with(prefix))
        })
        .collect();
    let locations: Vec<_> = block
        .iter()
        .enumerate()
        .filter_map(|(index, line)| location(line).map(|location| (index, location)))
        .collect();
    if !matches!(locations.first(), Some((0, (true, _, _, _))))
        || locations
            .iter()
            .skip(1)
            .any(|(_, (primary, _, _, _))| *primary)
    {
        return false;
    }
    let primary_line = locations[0].1.2.to_string();
    let primary_end = locations.get(1).map_or(block.len(), |(offset, _)| *offset);
    let primary_segment = &block[1..primary_end];
    let multiline_primary = primary_segment
        .iter()
        .position(|line| {
            line.split_once("| ").is_some_and(|(number, code)| {
                number.trim() == primary_line && code.starts_with("/ ")
            })
        })
        .is_some_and(|open| {
            primary_segment[open + 1..].iter().any(|line| {
                line.split_once("| ").is_some_and(|(number, marker)| {
                    number.trim().is_empty()
                        && marker
                            .strip_prefix('|')
                            .and_then(|marker| marker.strip_suffix("^ assertion failed"))
                            .is_some_and(|gutter| {
                                !gutter.is_empty() && gutter.bytes().all(|byte| byte == b'_')
                            })
                })
            })
        });
    let line_number = expected.line.to_string();
    let mut exact = 0;
    for (index, (offset, (primary, path, line, column))) in locations.iter().enumerate() {
        if (*path, *line, *column) != (proof.path, expected.line, expected.column) {
            continue;
        }
        let end = locations
            .get(index + 1)
            .map_or(block.len(), |(offset, _)| *offset);
        let segment = &block[*offset + 1..end];
        let echoed = segment.iter().position(|line| {
            line.split_once("| ").is_some_and(|(number, line)| {
                number.trim() == line_number
                    && (line == expected.source_line
                        || ((expected.multiline || (!*primary && multiline_primary))
                            && line.strip_prefix("  ") == Some(expected.source_line)))
            })
        });
        if let Some(echoed) = echoed
            && (*primary
                || segment[echoed + 1..]
                    .iter()
                    .any(|line| line.trim_end().ends_with(" in this macro invocation")))
        {
            exact += 1;
        }
    }
    exact == 1
}

#[cfg(test)]
pub(super) fn has_registered_assertion(source: &str, cfg: &str, proof: &ProofRegistration) -> bool {
    expected_assertion(source, cfg, proof).is_ok()
}

#[cfg(test)]
pub(super) fn fixture_diagnostic(source: &str, cfg: &str, proof: &ProofRegistration) -> String {
    let expected = expected_assertion(source, cfg, proof).unwrap();
    format!(
        "error: assertion failed\n --> {}:{}:{}\n  |\n{} | {}\n  | assertion failed",
        proof.path, expected.line, expected.column, expected.line, expected.source_line
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proof_schedule;
    use std::{fs, path::Path};

    #[test]
    fn ambiguous_assertion_or_wrong_cfg_function_never_produces_a_span() {
        let proof = ProofRegistration {
            path: "fixture/formal.rs",
            positive: "formal::positive",
            negative: "formal::negative",
            assertion: "assert(false)",
        };
        for source in [
            "verus! { #[cfg(cockpit_verus_negative)] fn negative() { assert(false); assert(false); } }",
            "verus! { #[cfg(cockpit_verus_negative)] fn other() { assert(false); } }",
            "verus! { #[cfg(cockpit_verus_negative_other)] fn negative() { assert(false); } }",
            "verus! { #[cfg(cockpit_verus_negative)] fn negative() { } fn other() { assert(false); } }",
        ] {
            assert!(expected_assertion(source, "cockpit_verus_negative", &proof).is_err());
        }
    }

    #[test]
    fn macro_expansion_requires_exact_secondary_invocation_in_same_diagnostic() {
        let proof = ProofRegistration {
            path: "fixture/formal.rs",
            positive: "formal::positive",
            negative: "formal::negative",
            assertion: "example!(false)",
        };
        let source = "verus! {\n#[cfg(cockpit_verus_negative)]\nfn negative() {\n    assert(example!(false));\n}\n}";
        let cfg = "cockpit_verus_negative";
        let valid = "error: assertion failed\n --> fixture/rule.rs:3:9\n  |\n3 | expanded expression\n  | assertion failed\n  |\n ::: fixture/formal.rs:4:12\n  |\n4 |     assert(example!(false));\n  | -------- in this macro invocation";
        assert!(matches(valid, source, cfg, &proof));
        for invalid in [
            valid.replace("fixture/formal.rs:4:12", "fixture/formal.rs:4:13"),
            valid.replace("fixture/formal.rs:4:12", "fixture/other.rs:4:12"),
            valid.replace("in this macro invocation", "unrelated note"),
            valid.replace(" :::", "error: another error\n :::"),
            format!("{valid}\n{valid}"),
        ] {
            assert!(!matches(&invalid, source, cfg, &proof), "{invalid}");
        }
    }

    #[test]
    fn multiline_macro_primary_gutter_preserves_the_exact_single_line_secondary() {
        let proof = ProofRegistration {
            path: "fixture/formal.rs",
            positive: "formal::positive",
            negative: "formal::negative",
            assertion: "example!(false)",
        };
        let source = "verus! {\n#[cfg(cockpit_verus_negative)]\nfn negative() {\n    assert(example!(false));\n}\n}";
        let cfg = "cockpit_verus_negative";
        let valid = "error: assertion failed\n --> fixture/rule.rs:3:9\n  |\n3 | /         match value {\n4 | |             false\n5 | |         }\n  | |_________^ assertion failed\n  |\n ::: fixture/formal.rs:4:12\n  |\n4 |       assert(example!(false));\n  |              -------- in this macro invocation";
        assert!(matches(valid, source, cfg, &proof));
        for invalid in [
            valid.replace("3 | / ", "3 |   "),
            valid.replace(
                "|_________^ assertion failed",
                " __________^ assertion failed",
            ),
            valid.replace("4 |       assert", "4 |        assert"),
            valid.replace("fixture/formal.rs:4:12", "fixture/formal.rs:4:13"),
            valid.replace(" in this macro invocation", " unrelated note"),
        ] {
            assert!(!matches(&invalid, source, cfg, &proof), "{invalid}");
        }
    }

    #[test]
    fn multiline_diagnostic_gutter_preserves_the_exact_bound_source_line() {
        let proof = ProofRegistration {
            path: "fixture/formal.rs",
            positive: "formal::positive",
            negative: "formal::negative",
            assertion: "assert(false ||",
        };
        let source = "verus! {\n#[cfg(cockpit_verus_negative)]\nfn negative() {\n    assert(false ||\n        false);\n}\n}";
        let diagnostic = "error: assertion failed\n --> fixture/formal.rs:4:12\n  |\n4 |       assert(false ||\n  | ________^\n5 | |         false);\n  | |__________^ assertion failed";
        let cfg = "cockpit_verus_negative";
        assert!(matches(diagnostic, source, cfg, &proof));
        assert!(!matches(
            &diagnostic.replace("       assert", "        assert"),
            source,
            cfg,
            &proof
        ));
    }

    #[test]
    fn independent_verus_trigger_notes_do_not_change_the_assertion_diagnostic() {
        let cfg = "cockpit_verus_negative";
        let proof = ProofRegistration {
            path: "fixture/formal.rs",
            positive: "formal::positive",
            negative: "formal::negative",
            assertion: "assert(false)",
        };
        let source =
            "verus! {\n#[cfg(cockpit_verus_negative)]\nfn negative() {\n    assert(false);\n}\n}";
        let exact = fixture_diagnostic(source, cfg, &proof);
        let note = "note: automatically chose triggers for this expression:\n --> fixture/formal.rs:9:24\n  |\n9 |     unrelated quantifier";
        assert!(matches(&format!("{exact}\n\n{note}"), source, cfg, &proof));
        let wrong = exact.replace("fixture/formal.rs:4:12", "fixture/formal.rs:4:1");
        assert_ne!(exact, wrong);
        assert!(!matches(&format!("{wrong}\n\n{note}"), source, cfg, &proof));
        let forged_note = exact.replacen("error: assertion failed", "note: unrelated assertion", 1);
        assert!(!matches(
            &format!("{wrong}\n\n{forged_note}"),
            source,
            cfg,
            &proof
        ));
        let second_location = " --> fixture/formal.rs:9:24\n  |\n9 |     unrelated quantifier";
        assert!(!matches(
            &format!("{exact}\n{second_location}"),
            source,
            cfg,
            &proof
        ));
        assert!(!matches(
            &format!("{exact}\n{note}\n{exact}"),
            source,
            cfg,
            &proof
        ));
    }

    #[test]
    fn every_registered_negative_has_one_exact_function_assertion_span() {
        let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let mut count = 0;
        for (_, proof) in proof_schedule::all_registered_proofs() {
            let source = fs::read_to_string(repository.join(proof.path)).unwrap();
            for phase in proof_schedule::required_phases(proof) {
                let Some(cfg) = phase.cfg else { continue };
                let span = expected_assertion(&source, cfg, phase.proof)
                    .unwrap_or_else(|error| panic!("{} {cfg}: {error:#}", proof.path));
                let diagnostic = fixture_diagnostic(&source, cfg, phase.proof);
                assert!(span.column > 0 && matches(&diagnostic, &source, cfg, phase.proof));
                count += 1;
            }
        }
        assert!(count > 0);
        eprintln!("exact registered negative source spans: {count}");
    }
}
