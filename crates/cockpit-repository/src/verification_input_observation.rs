use cockpit_core::Digest;
use cockpit_verification::{
    FileObservation, InputObservations, ObservedReference, PartialExecutionObservation,
    ReferenceOrigin, VerificationReceipt,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ObservationComparison {
    Changed,
    SameObservedBytes,
    Unknown,
}

#[derive(Clone, Copy)]
pub(crate) struct ObservationBudget {
    pub(crate) maximum_references: usize,
    pub(crate) maximum_file_bytes: usize,
    pub(crate) maximum_total_bytes: usize,
}

fn normalized_relative_reference(reference: &str) -> Option<&str> {
    let reference = reference.strip_prefix("./").unwrap_or(reference);
    (comparison::ordinary_reference_lexical_bytes(reference.as_bytes())
        && Path::new(reference)
            .components()
            .all(|part| matches!(part, Component::Normal(_))))
    .then_some(reference)
}

fn direct_script_argument<'a>(program: &str, args: &'a [String]) -> Option<&'a str> {
    let (program, args) = cockpit_protocol::verification_environment_prefixed_target(program, args)
        .unwrap_or((program, args));
    let basename = Path::new(program).file_name()?.to_str()?;
    let node = basename == "node" || (cfg!(windows) && basename.eq_ignore_ascii_case("node.exe"));
    if !node {
        return None;
    }
    normalized_relative_reference(comparison::first_direct_script_argument(args)?)
}

pub(crate) fn observe_explicit_regular_file(
    root: &Path,
    reference: &str,
    maximum_bytes: usize,
    within_observation_scope: impl Fn(&str) -> bool,
) -> FileObservation {
    let Some(reference) = normalized_relative_reference(reference) else {
        return FileObservation::Unavailable;
    };
    if !within_observation_scope(reference) {
        return FileObservation::OutsideObservationScope;
    }
    match crate::registered_worktree_evidence::read_current_evidence_record(
        root,
        reference,
        maximum_bytes,
    ) {
        Ok(bytes) => FileObservation::Observed {
            content_digest: Digest::sha256_bytes(&bytes),
            byte_count: bytes.len(),
        },
        Err(_) => FileObservation::Unavailable,
    }
}

pub(crate) fn observe_input_references(
    root: &Path,
    actual_cwd: &Path,
    program: &str,
    args: &[String],
    declared_inputs: &[String],
    budget: ObservationBudget,
    within_observation_scope: impl Fn(&str) -> bool,
) -> InputObservations {
    let mut result = InputObservations {
        schema_version: 1,
        unsupported_cwd: actual_cwd != root,
        invalid_declared_reference: false,
        truncated: false,
        references: Vec::new(),
    };
    if result.unsupported_cwd {
        return result;
    }
    let mut candidates = BTreeMap::<String, BTreeSet<ReferenceOrigin>>::new();
    for reference in declared_inputs {
        if let Some(reference) = normalized_relative_reference(reference) {
            candidates
                .entry(reference.to_owned())
                .or_default()
                .insert(ReferenceOrigin::DeclaredInput);
        } else {
            result.invalid_declared_reference = true;
        }
    }
    if let Some(reference) = direct_script_argument(program, args) {
        candidates
            .entry(reference.to_owned())
            .or_default()
            .insert(ReferenceOrigin::DirectScriptArgument);
    }
    for argument in args {
        if argument.contains('/')
            && let Some(reference) = normalized_relative_reference(argument)
        {
            candidates
                .entry(reference.to_owned())
                .or_default()
                .insert(ReferenceOrigin::ExplicitPathArgument);
        }
    }
    result.truncated = candidates.len() > budget.maximum_references;
    let mut remaining = budget.maximum_total_bytes;
    for (reference, origins) in candidates.into_iter().take(budget.maximum_references) {
        let observation = if !within_observation_scope(&reference) {
            FileObservation::OutsideObservationScope
        } else {
            let limit = remaining.min(budget.maximum_file_bytes);
            if limit == 0 {
                FileObservation::ObservationBudgetExhausted
            } else {
                let observed = observe_explicit_regular_file(
                    root,
                    &reference,
                    limit,
                    &within_observation_scope,
                );
                if let FileObservation::Observed { byte_count, .. } = &observed {
                    remaining -= *byte_count;
                }
                observed
            }
        };
        result.references.push(ObservedReference {
            reference,
            origins,
            observation,
        });
    }
    result
}

#[path = "verification_input_observation_compare.rs"]
mod comparison;
pub(crate) use comparison::{candidate_obligation, classify_partial_observation};

pub(crate) fn attach_single_node_partial_observation(
    receipt: &mut VerificationReceipt,
    expected_node: &str,
    expected_command_digest: &str,
    observation: PartialExecutionObservation,
) -> Result<(), &'static str> {
    let [record] = receipt.execution_records.as_mut_slice() else {
        return Err("partial input observation requires one actual execution record");
    };
    if record.node_id != expected_node
        || record.command_digest != expected_command_digest
        || !record.spawned
        || record.partial_execution_observation.is_some()
    {
        return Err("partial input observation identity mismatch");
    }
    record.partial_execution_observation = Some(observation);
    Ok(())
}

pub(crate) fn observe_declared_request(
    root: &Path,
    request: &crate::RepositoryVerificationRequest,
    scope: impl Fn(&str) -> bool,
) -> InputObservations {
    observe_declared_argv(root, &request.program, &request.args, scope)
}

pub(crate) fn observe_declared_argv(
    root: &Path,
    program: &str,
    args: &[String],
    scope: impl Fn(&str) -> bool,
) -> InputObservations {
    observe_input_references(
        root,
        root,
        program,
        args,
        &[],
        ObservationBudget {
            maximum_references: 32,
            maximum_file_bytes: 1024 * 1024,
            maximum_total_bytes: 4 * 1024 * 1024,
        },
        scope,
    )
}

pub(crate) fn has_explicit_input_obligation(
    root: &Path,
    request: &crate::RepositoryVerificationRequest,
) -> bool {
    let candidates = observe_declared_request(root, request, |_| false);
    candidate_obligation(&candidates)
}

pub(crate) fn explicitly_denied_reference(
    root: &Path,
    request: &crate::RepositoryVerificationRequest,
    denied: &[String],
) -> Option<String> {
    let candidates = observe_declared_request(root, request, |_| false);
    if candidates.truncated || candidates.invalid_declared_reference {
        return Some("unclassified explicit input inventory".into());
    }
    candidates.references.into_iter().find_map(|candidate| {
        denied
            .iter()
            .any(|pattern| {
                crate::scope_pattern_matches_path(pattern, &candidate.reference) != Some(false)
            })
            .then_some(candidate.reference)
    })
}

#[cfg(test)]
mod tests {
    use super::comparison::compare_observations;
    use super::*;

    fn budget() -> ObservationBudget {
        ObservationBudget {
            maximum_references: 16,
            maximum_file_bytes: 4096,
            maximum_total_bytes: 8192,
        }
    }

    #[test]
    fn explicit_denied_input_is_rejected_without_reading_or_restricting_unrelated_paths() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let request = crate::RepositoryVerificationRequest {
            node_id: "synthetic".into(),
            program: "node".into(),
            args: vec!["node_modules/fixture/helper.js".into()],
            scope: vec!["**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: "synthetic".into(),
            base_commit: None,
            workers: 1,
            work_item_id: Some("WI-SYNTHETIC".into()),
            timeout_seconds: None,
            policy: crate::RepositoryVerificationPolicy::NeverReuse,
        };
        assert_eq!(
            explicitly_denied_reference(root, &request, &["node_modules/**".into()]),
            Some("node_modules/fixture/helper.js".into())
        );
        assert_eq!(
            explicitly_denied_reference(root, &request, &["SKILL.md".into()]),
            None
        );
        assert!(std::fs::read_dir(root).unwrap().next().is_none());
        let mut generic = request;
        generic.program = "synthetic-tool".into();
        generic.args = vec!["node_modules/fixture/opaque".into()];
        assert_eq!(
            explicitly_denied_reference(root, &generic, &["node_modules/**".into()]),
            Some("node_modules/fixture/opaque".into())
        );
    }

    #[test]
    fn declared_environment_prefix_does_not_hide_the_script_reference() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let (program, args) = cockpit_protocol::parse_verification_argv(
            "COCKPIT_SYNTHETIC_FLAG=one SECOND_FLAG=two node helper.js harmless-argument",
        )
        .unwrap();
        assert_eq!(program, "env");
        assert_eq!(direct_script_argument(&program, &args), Some("helper.js"));
        let denied =
            observe_input_references(root, root, &program, &args, &[], budget(), |_| false);
        assert_eq!(denied.references.len(), 1);
        assert_eq!(denied.references[0].reference, "helper.js");
        assert_eq!(
            denied.references[0].observation,
            FileObservation::OutsideObservationScope
        );
        assert_eq!(direct_script_argument("env", &["--version".into()]), None);
        assert_eq!(direct_script_argument("env", &["A=one".into()]), None);
    }

    #[test]
    fn normalized_reference_lexical_matches_previous_utf8_language() {
        fn check(original: &str) {
            let reference = original.strip_prefix("./").unwrap_or(original);
            let lexical = !reference.is_empty()
                && !reference.starts_with('-')
                && !reference.contains(['\\', ':', '\0'])
                && reference
                    .split('/')
                    .all(|part| !part.is_empty() && part != "." && part != "..");
            assert_eq!(
                comparison::ordinary_reference_lexical_bytes(reference.as_bytes()),
                lexical,
                "{original:?}"
            );
            let normal_components = Path::new(reference)
                .components()
                .all(|part| matches!(part, Component::Normal(_)));
            assert_eq!(
                normalized_relative_reference(original),
                (lexical && normal_components).then_some(reference),
                "{original:?}"
            );
        }
        fn visit(prefix: &mut String, remaining: usize, alphabet: &[char]) {
            check(prefix);
            if remaining > 0 {
                for &character in alphabet {
                    prefix.push(character);
                    visit(prefix, remaining - 1, alphabet);
                    prefix.pop();
                }
            }
        }
        visit(
            &mut String::new(),
            4,
            &[
                'a', '.', '/', '-', '\\', ':', '\0', '\t', ' ', '日', 'é', '😀',
            ],
        );
        for reference in [
            "./a",
            "././a",
            "./-a",
            "./",
            "a/-b",
            "a/..hidden",
            "a/.hidden",
            "a/..hidden/é",
            "a.",
            "a..",
            "a/...",
            "中文/目录/😀",
            "./日本語",
            " a/ b ",
            "a/\u{2003}",
            "a/\u{85}",
            "a/\r\n",
            "///",
            "a//b",
            "a/.",
            "a/..",
            "././",
            "a/\0b",
            "a/é:b",
            "a/😀\\b",
        ] {
            check(reference);
        }
    }

    #[test]
    fn direct_script_with_trailing_arguments_keeps_the_first_reference() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let args = ["helper.js".to_owned(), "harmless-argument".to_owned()];
        let script = root.join("helper.js");
        std::fs::write(&script, b"benign-data-a").unwrap();
        let observed = observe_input_references(root, root, "node", &args, &[], budget(), |_| true);
        assert_eq!(observed.references.len(), 1);
        assert_eq!(observed.references[0].reference, "helper.js");
        assert!(
            observed.references[0]
                .origins
                .contains(&ReferenceOrigin::DirectScriptArgument)
        );
        assert!(matches!(
            observed.references[0].observation,
            FileObservation::Observed { .. }
        ));
        let denied = observe_input_references(root, root, "node", &args, &[], budget(), |_| false);
        assert_eq!(
            denied.references[0].observation,
            FileObservation::OutsideObservationScope
        );
        assert_eq!(direct_script_argument("node", &[]), None);
        assert_eq!(direct_script_argument("node", &["--version".into()]), None);
        assert_eq!(direct_script_argument("synthetic-tool", &args), None);
    }

    #[test]
    fn ignored_layout_direct_argument_content_change_and_restore_are_observed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let reference = "node_modules/fixture/helper.js";
        let script = root.join(reference);
        std::fs::create_dir_all(script.parent().unwrap()).unwrap();
        std::fs::write(root.join(".gitignore"), "node_modules/\n").unwrap();
        let args = [reference.to_owned()];
        let observe = || {
            observe_input_references(root, root, "node", &args, &[], budget(), |path| {
                path == reference
            })
        };
        std::fs::write(&script, b"benign-data-a").unwrap();
        let a = observe();
        std::fs::write(&script, b"benign-data-b").unwrap();
        let b = observe();
        assert_eq!(compare_observations(&a, &b), ObservationComparison::Changed);
        std::fs::write(&script, b"benign-data-a").unwrap();
        let restored = observe();
        assert_eq!(
            compare_observations(&b, &restored),
            ObservationComparison::Changed
        );
        assert_eq!(
            compare_observations(&a, &restored),
            ObservationComparison::SameObservedBytes
        );
        std::fs::remove_file(&script).unwrap();
        assert_eq!(
            compare_observations(&a, &observe()),
            ObservationComparison::Unknown
        );
    }

    #[test]
    fn generic_path_tokens_and_explicit_declared_files_are_observed_without_guessing_bare_tokens() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir(root.join("data")).unwrap();
        std::fs::write(root.join("data/input.txt"), b"one").unwrap();
        std::fs::write(root.join("settings"), b"two").unwrap();
        std::fs::write(root.join("test"), b"ordinary-token").unwrap();
        let args = [
            "data/input.txt".to_owned(),
            "test".to_owned(),
            "./data/input.txt".to_owned(),
        ];
        let declared = ["settings".to_owned()];
        let observed =
            observe_input_references(root, root, "some-tool", &args, &declared, budget(), |r| {
                matches!(r, "data/input.txt" | "settings")
            });
        assert_eq!(observed.references.len(), 2);
        assert!(
            observed
                .references
                .iter()
                .all(|entry| matches!(&entry.observation, FileObservation::Observed { .. }))
        );
        assert!(
            !observed
                .references
                .iter()
                .any(|entry| entry.reference == "test")
        );
    }

    #[test]
    fn outside_scope_and_invalid_declarations_do_not_become_observed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let args = ["data/private.txt".to_owned()];
        let declared = ["../outside.txt".to_owned()];
        let observed =
            observe_input_references(root, root, "some-tool", &args, &declared, budget(), |_| {
                false
            });
        assert!(observed.invalid_declared_reference);
        assert_eq!(
            observed.references[0].observation,
            FileObservation::OutsideObservationScope
        );
        assert_eq!(
            compare_observations(&observed, &observed),
            ObservationComparison::Unknown
        );
    }

    #[cfg(unix)]
    #[test]
    fn bounded_read_rejects_symlink_and_oversized_file() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("target"), b"benign-data").unwrap();
        std::os::unix::fs::symlink("target", root.join("alias")).unwrap();
        assert_eq!(
            observe_explicit_regular_file(root, "alias", 4096, |_| true),
            FileObservation::Unavailable
        );
        assert_eq!(
            observe_explicit_regular_file(root, "target", 3, |_| true),
            FileObservation::Unavailable
        );
    }

    #[test]
    fn explicit_result_reference_distinguishes_markers() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let path = "marker.txt";
        std::fs::write(root.join(path), b"BENIGN_MARKER_A").unwrap();
        let a = observe_explicit_regular_file(root, path, 4096, |r| r == path);
        std::fs::write(root.join(path), b"BENIGN_MARKER_B").unwrap();
        let b = observe_explicit_regular_file(root, path, 4096, |r| r == path);
        assert!(matches!(a, FileObservation::Observed { .. }));
        assert!(matches!(b, FileObservation::Observed { .. }));
        assert_ne!(a, b);
    }
}
