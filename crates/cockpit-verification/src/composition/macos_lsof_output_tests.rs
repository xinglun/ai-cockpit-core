use super::inspect_lsof_worktree_output;
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::{ExitStatus, Output};

fn output(code: i32, stdout: &[u8], stderr: &[u8]) -> Output {
    Output {
        status: ExitStatus::from_raw(code << 8),
        stdout: stdout.to_vec(),
        stderr: stderr.to_vec(),
    }
}

#[test]
fn empty_no_match_with_permission_diagnostic_is_unknown() {
    let result = inspect_lsof_worktree_output(
        Path::new("/tmp/worktree with spaces"),
        &output(
            1,
            b"",
            b"lsof: cannot inspect directory: Permission denied\n",
        ),
    );
    assert!(
        result.is_err(),
        "a diagnostic is not a complete negative observation"
    );
}

#[test]
fn successful_output_with_warning_is_unknown() {
    let result = inspect_lsof_worktree_output(
        Path::new("/tmp/worktree with spaces"),
        &output(
            0,
            b"p42\nn/tmp/worktree with spaces/file\n",
            b"lsof: observation incomplete\n",
        ),
    );
    assert!(
        result.is_err(),
        "partial observation must retain the worktree"
    );
}

#[test]
fn status_one_with_matching_output_is_unknown() {
    let result = inspect_lsof_worktree_output(
        Path::new("/tmp/worktree with spaces"),
        &output(1, b"p42\nn/tmp/worktree with spaces/file\n", b""),
    );
    assert!(
        result.is_err(),
        "an incomplete observation must retain the worktree"
    );
}

#[test]
fn invalid_utf8_observation_is_unknown() {
    let result = inspect_lsof_worktree_output(
        Path::new("/tmp/worktree with spaces"),
        &output(0, b"p42\nn/tmp/\xff\n", b""),
    );
    assert!(
        result.is_err(),
        "lossy decoding cannot prove an empty reference set"
    );
}

#[test]
fn matching_path_without_process_identity_is_unknown() {
    let result = inspect_lsof_worktree_output(
        Path::new("/tmp/worktree with spaces"),
        &output(0, b"n/tmp/worktree with spaces/file\n", b""),
    );
    assert!(
        result.is_err(),
        "a matching file without a PID cannot be clear"
    );
}

#[test]
fn matching_path_with_invalid_process_identity_is_unknown() {
    let result = inspect_lsof_worktree_output(
        Path::new("/tmp/worktree with spaces"),
        &output(0, b"pnot-a-pid\nn/tmp/worktree with spaces/file\n", b""),
    );
    assert!(
        result.is_err(),
        "malformed process identity must fail closed"
    );
}

#[test]
fn complete_empty_no_match_is_clear() {
    assert_eq!(
        inspect_lsof_worktree_output(Path::new("/tmp/worktree with spaces"), &output(1, b"", b""),),
        Ok(None),
    );
}

#[test]
fn valid_process_in_spaced_worktree_is_retained() {
    assert_eq!(
        inspect_lsof_worktree_output(
            Path::new("/tmp/worktree with spaces"),
            &output(0, b"p42\nn/tmp/worktree with spaces/file\n", b""),
        ),
        Ok(Some(42)),
    );
}

#[test]
fn component_prefix_is_not_a_worktree_reference() {
    assert_eq!(
        inspect_lsof_worktree_output(
            Path::new("/tmp/worktree with spaces"),
            &output(0, b"p42\nn/tmp/worktree with spaces-other/file\n", b""),
        ),
        Ok(None),
    );
}

#[test]
fn successful_empty_listing_is_unknown() {
    assert!(
        inspect_lsof_worktree_output(Path::new("/tmp/worktree with spaces"), &output(0, b"", b""),)
            .is_err()
    );
}

#[test]
fn unexpected_selected_field_is_unknown() {
    assert!(
        inspect_lsof_worktree_output(
            Path::new("/tmp/worktree with spaces"),
            &output(0, b"p42\ng42\nn/tmp/other/file\n", b""),
        )
        .is_err()
    );
}

#[test]
fn process_only_listing_is_unknown() {
    assert!(
        inspect_lsof_worktree_output(
            Path::new("/tmp/worktree with spaces"),
            &output(0, b"p42\n", b""),
        )
        .is_err()
    );
}

#[test]
fn next_process_cannot_complete_the_previous_process() {
    assert!(
        inspect_lsof_worktree_output(
            Path::new("/tmp/worktree with spaces"),
            &output(0, b"p42\np43\nn/tmp/other/file\n", b""),
        )
        .is_err()
    );
}

#[test]
fn descriptor_without_name_is_unknown() {
    assert!(
        inspect_lsof_worktree_output(
            Path::new("/tmp/worktree with spaces"),
            &output(0, b"p42\nfcwd\n", b""),
        )
        .is_err()
    );
}

#[test]
fn next_descriptor_cannot_complete_the_previous_descriptor() {
    assert!(
        inspect_lsof_worktree_output(
            Path::new("/tmp/worktree with spaces"),
            &output(0, b"p42\nfcwd\nf1\nn/tmp/other/file\n", b""),
        )
        .is_err()
    );
}

#[test]
fn unbound_unrelated_name_is_unknown() {
    assert!(
        inspect_lsof_worktree_output(
            Path::new("/tmp/worktree with spaces"),
            &output(0, b"n/tmp/other/file\n", b""),
        )
        .is_err()
    );
}

#[test]
fn empty_or_relative_file_name_is_unknown() {
    for source in [b"p42\nn\n".as_slice(), b"p42\nnrelative/file\n".as_slice()] {
        assert!(
            inspect_lsof_worktree_output(
                Path::new("/tmp/worktree with spaces"),
                &output(0, source, b""),
            )
            .is_err(),
            "{source:?}"
        );
    }
}

#[test]
fn unterminated_listing_is_unknown() {
    assert!(
        inspect_lsof_worktree_output(
            Path::new("/tmp/worktree with spaces"),
            &output(0, b"p42\nn/tmp/other/file", b""),
        )
        .is_err()
    );
}

#[test]
fn escaped_or_control_bearing_name_is_unknown() {
    let sources: &[&[u8]] = &[
        b"p42\nn/tmp/other/\\x20file\n",
        b"p42\nn/tmp/other/file\tname\n",
        b"p42\r\nn/tmp/other/file\r\n",
        b"p42\nn/tmp/other/\0file\n",
        b"p42\nn/tmp/other/\x7ffile\n",
        b"p42\nn/tmp/other/\xc2\x85file\n",
    ];
    for source in sources {
        assert!(
            inspect_lsof_worktree_output(
                Path::new("/tmp/worktree with spaces"),
                &output(0, source, b""),
            )
            .is_err(),
            "{source:?}"
        );
    }
}

#[test]
fn oversized_listing_is_unknown() {
    let mut source = b"p42\n".to_vec();
    while source.len() <= super::MAX_OUTPUT_BYTES {
        source.extend_from_slice(b"n/tmp/other/file\n");
    }
    assert!(
        inspect_lsof_worktree_output(
            Path::new("/tmp/worktree with spaces"),
            &output(0, &source, b""),
        )
        .is_err()
    );
}

#[test]
fn pid_must_be_a_canonical_platform_process_identity() {
    for pid in ["4294967295", "+42", "0", "042"] {
        let source = format!("p{pid}\nn/tmp/other/file\n");
        assert!(
            inspect_lsof_worktree_output(
                Path::new("/tmp/worktree with spaces"),
                &output(0, source.as_bytes(), b""),
            )
            .is_err(),
            "{pid}"
        );
    }
}

#[test]
fn malformed_tail_is_not_hidden_by_a_positive_reference() {
    assert!(
        inspect_lsof_worktree_output(
            Path::new("/tmp/worktree with spaces"),
            &output(0, b"p42\nn/tmp/worktree with spaces/file\nqbad\n", b""),
        )
        .is_err()
    );
}

#[test]
fn legacy_implicit_descriptors_are_accepted() {
    assert_eq!(
        inspect_lsof_worktree_output(
            Path::new("/tmp/worktree with spaces"),
            &output(0, b"p42\nfcwd\nn/tmp/worktree with spaces/file\n", b""),
        ),
        Ok(Some(42))
    );
    assert_eq!(
        inspect_lsof_worktree_output(
            Path::new("/tmp/worktree with spaces"),
            &output(0, b"p42\nf1\nn/tmp/other/file\n", b""),
        ),
        Ok(None)
    );
    assert_eq!(
        inspect_lsof_worktree_output(
            Path::new("/tmp/worktree with spaces"),
            &output(
                0,
                "p42\nfcwd\nn/tmp/worktree with spaces/確認\n".as_bytes(),
                b"",
            ),
        ),
        Ok(Some(42))
    );
}

#[test]
fn complete_process_and_file_sets_keep_matching_identity() {
    assert_eq!(
        inspect_lsof_worktree_output(
            Path::new("/tmp/worktree with spaces"),
            &output(
                0,
                b"p42\nfcwd\nn/tmp/other/file\nf1\nn/tmp/other/second\np43\nfcwd\nn/tmp/worktree with spaces/file\nf2\nn/tmp/other/third\n",
                b"",
            ),
        ),
        Ok(Some(43))
    );
}

#[test]
fn partial_lsof_only_a_fresh_complete_observation_can_resolve_unknown() {
    use std::{collections::VecDeque, time::Duration};
    let root = Path::new("/tmp/worktree with spaces");
    let partial = || output(1, b"p42\nn/tmp/worktree with spaces/file\n", b"");
    for (complete, expected) in [
        (output(1, b"", b""), Ok(None)),
        (
            output(0, b"p42\nn/tmp/worktree with spaces/file\n", b""),
            Ok(Some(42)),
        ),
    ] {
        let mut queries = VecDeque::from([partial(), complete]);
        let result = super::observe_lsof_with_bounded_retry(root, Duration::from_secs(2), |_| {
            Ok(queries.pop_front().expect("one fresh observation"))
        });
        assert_eq!(result, expected);
        assert!(queries.is_empty());
    }
    let mut count = 0;
    let result = super::observe_lsof_with_bounded_retry(root, Duration::from_secs(2), |_| {
        count += 1;
        Ok(partial())
    });
    assert_eq!(count, 3);
    assert_eq!(result, Err("lsof exited with status Some(1)".into()));
}

#[test]
fn lsof_retry_never_masks_diagnostics_or_exhausted_budget() {
    use std::time::Duration;
    let root = Path::new("/tmp/worktree with spaces");
    let mut count = 0;
    let result = super::observe_lsof_with_bounded_retry(root, Duration::from_secs(2), |_| {
        count += 1;
        Ok(output(
            1,
            b"p42\nn/tmp/worktree with spaces/file\n",
            b"permission denied",
        ))
    });
    assert_eq!(count, 1);
    assert!(result.unwrap_err().contains("permission denied"));
    let result = super::observe_lsof_with_bounded_retry(root, Duration::ZERO, |_| {
        panic!("expired observation budget cannot admit another query")
    });
    assert!(result.is_err());
}
