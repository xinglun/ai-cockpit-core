use super::*;

const RUN: &str = "   Running unittests src/main.rs (/private/target/aarch64-unknown-linux-gnu/debug/build/cockpit-cli/0123456789abcdef/out/ai_cockpit-0123456789abcdef)\n";
const FRAME: &str = "\nrunning 1 test\ntest fixture::synthetic ... FAILED\n\nfailures:\n    fixture::synthetic\n\ntest result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\n";

const FOREIGN: &str = "Running unrelated (synthetic-hidden-path)\n";

#[test]
fn stage_keeps_stdout_shape_independent_of_running_and_never_exports_a_case() {
    for (stderr, expected, other) in [
        (String::new(), Count::Zero, Count::Zero),
        (RUN.to_owned(), Count::One, Count::Zero),
        (FOREIGN.to_owned(), Count::Zero, Count::One),
        (format!("{RUN}{RUN}"), Count::Multiple, Count::Zero),
        (format!("{FOREIGN}{FOREIGN}"), Count::Zero, Count::Multiple),
        (format!("{RUN}{FOREIGN}"), Count::One, Count::One),
    ] {
        let observation = observe(
            FRAME,
            &format!("Finished `test` profile [unoptimized] target(s) in 2s\n{stderr}"),
        )
        .unwrap();
        assert!(observation.test_profile_finished_marker);
        assert_eq!(observation.expected_running, expected);
        assert_eq!(observation.other_running, other);
        assert_eq!(
            observation.stdout,
            Some(StdoutShape {
                header_markers: Count::One,
                footer_markers: Count::One,
                consistent_failed_shape: true,
            })
        );
        let wire = observation.line();
        assert!(wire.contains("stdout_frame=consistent_failed_stdout_shape"));
        assert!(
            !wire.contains("fixture::synthetic")
                && !wire.contains("/private/")
                && !wire.contains("synthetic-hidden-path")
        );
    }
}

#[test]
fn running_families_refuse_foreign_arm_target_and_mismatched_artifact_without_hiding_stdout() {
    for row in [
        RUN.replace("src/main.rs", "src/lib.rs"),
        RUN.replace("aarch64-unknown-linux-gnu", "x86_64-unknown-linux-gnu"),
        RUN.replace(
            "out/ai_cockpit-0123456789abcdef",
            "out/ai_cockpit-0123456789abcd00",
        ),
    ] {
        let observation = observe(FRAME, &row).unwrap();
        assert_eq!(
            (observation.expected_running, observation.other_running),
            (Count::Zero, Count::One)
        );
        assert!(observation.stdout.unwrap().consistent_failed_shape);
    }
    let contradictory = format!(
        "{RUN}error: could not compile `cockpit-cli` (bin \"ai-cockpit\" test)\nerror: linking with `cc` failed: exit status: 1\n"
    );
    let observation = observe(FRAME, &contradictory).unwrap();
    assert!(observation.compile_error_marker && observation.linker_error_marker);
    assert!(observation.stdout.unwrap().consistent_failed_shape);
}

#[test]
fn stdout_counts_incomplete_mixed_and_over_bound_without_accepting_a_frame() {
    let mut too_many_verdicts = String::from("running 257 tests\n");
    for n in 0..256 {
        too_many_verdicts.push_str(&format!("test pass_{n} ... ok\n"));
    }
    too_many_verdicts.push_str("test lost ... FAILED\ntest result: FAILED. 256 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\n");
    for (input, headers, footers) in [
        (String::new(), Count::Zero, Count::Zero),
        ("running 1 test\n".to_owned(), Count::One, Count::Zero),
        (format!("{FRAME}{FRAME}"), Count::Multiple, Count::Multiple),
        (too_many_verdicts, Count::One, Count::One),
        (
            FRAME.replace("1 failed", "5 failed"),
            Count::One,
            Count::One,
        ),
        (
            FRAME.replace("0 filtered out", "1 filtered out"),
            Count::One,
            Count::One,
        ),
        (
            FRAME.replace("running 1 test", "running 0 tests"),
            Count::One,
            Count::One,
        ),
        (
            FRAME.replace(
                "fixture::synthetic ... FAILED",
                "fixture::synthetic ... ignored",
            ),
            Count::One,
            Count::One,
        ),
        (format!("{FOREIGN}{FRAME}"), Count::One, Count::One),
    ] {
        assert_eq!(
            observe(&input, RUN).unwrap().stdout,
            Some(StdoutShape {
                header_markers: headers,
                footer_markers: footers,
                consistent_failed_shape: false,
            })
        );
    }
    for over in [
        format!("{}\n", "a".repeat(4096)),
        "\n".repeat(1025),
        "a\n".repeat(33000),
    ] {
        let observation = observe(&over, RUN).unwrap();
        assert_eq!(observation.stdout, None);
        assert_eq!(observation.expected_running, Count::One);
    }
    assert!(observe(FRAME.trim_end(), RUN).is_none());
    assert!(observe(FRAME, &RUN.replace('\n', "\r\n")).is_none());
}

#[test]
fn branch_binds_native_exact_group_arguments_and_owned_failure() {
    let args = ["--bin".to_owned(), "ai-cockpit".to_owned()];
    assert!(eligible(
        TARGET,
        GROUP,
        "cockpit-cli",
        "bin",
        "ai-cockpit",
        &args,
        1,
        true
    ));
    assert!(!eligible(
        "x86_64-unknown-linux-gnu",
        GROUP,
        "cockpit-cli",
        "bin",
        "ai-cockpit",
        &args,
        1,
        true
    ));
    assert!(!eligible(
        TARGET,
        "cockpit-cli/lib/ai-cockpit",
        "cockpit-cli",
        "bin",
        "ai-cockpit",
        &args,
        1,
        true
    ));
    assert!(!eligible(
        TARGET,
        GROUP,
        "cockpit-cli",
        "bin",
        "ai-cockpit",
        &args,
        2,
        true
    ));
    assert!(!eligible(
        TARGET,
        GROUP,
        "cockpit-cli",
        "bin",
        "ai-cockpit",
        &args,
        1,
        false
    ));
}
