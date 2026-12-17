use super::*;

const RUN: &str = "   Running unittests src/main.rs (/private/target/aarch64-unknown-linux-gnu/debug/build/cockpit-cli/0123456789abcdef/out/ai_cockpit-0123456789abcdef)\n";
const FRAME: &str = "\nrunning 1 test\ntest fixture::synthetic ... FAILED\n\nfailures:\n    fixture::synthetic\n\ntest result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\n";

#[test]
fn stage_marks_bounded_stream_indicators_but_never_exports_a_case() {
    let observation = observe(
        FRAME,
        &format!("    Finished `test` profile [unoptimized] target(s) in 2s\n{RUN}"),
    )
    .unwrap();
    assert!(observation.test_profile_finished_marker);
    assert_eq!(observation.running, LaunchMarker::OneExpected);
    assert_eq!(observation.frame, Frame::OneStockFailedFrame);
    let wire = observation.line();
    assert!(wire.contains("stdout_frame=one_stock_failed_frame"));
    assert!(!wire.contains("fixture::synthetic") && !wire.contains("/private/"));
}

#[test]
fn missing_foreign_mixed_and_compiler_indicators_never_become_a_frame() {
    for (run, expected) in [
        ("".to_owned(), LaunchMarker::Absent),
        (
            RUN.replace("src/main.rs", "src/lib.rs"),
            LaunchMarker::Ambiguous,
        ),
        (
            RUN.replace("aarch64-unknown-linux-gnu", "x86_64-unknown-linux-gnu"),
            LaunchMarker::Ambiguous,
        ),
        (
            RUN.replace(
                "out/ai_cockpit-0123456789abcdef",
                "out/ai_cockpit-0123456789abcd00",
            ),
            LaunchMarker::Ambiguous,
        ),
        (format!("{RUN}{RUN}"), LaunchMarker::Ambiguous),
        (
            format!("{RUN}error: could not compile `cockpit-cli` (bin \"ai-cockpit\" test)\n"),
            LaunchMarker::OneExpected,
        ),
        (
            format!("{RUN}error: linking with `cc` failed: exit status: 1\n"),
            LaunchMarker::OneExpected,
        ),
    ] {
        let observation = observe(FRAME, &run).unwrap();
        assert_eq!(observation.running, expected);
        assert_eq!(observation.frame, Frame::NoCompleteBoundedFrame);
        assert_eq!(
            observation.compile_error_marker,
            run.contains("could not compile")
        );
        assert_eq!(
            observation.linker_error_marker,
            run.contains("linking with")
        );
    }
}

#[test]
fn bounded_stock_parser_does_not_assert_oversize_or_mixed_frames() {
    let mut large = String::from("running 257 tests\n");
    for n in 0..256 {
        large.push_str(&format!("test pass_{n} ... ok\n"));
    }
    large.push_str("test lost ... FAILED\ntest result: FAILED. 256 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\n");
    for frame in [
        large,
        format!("{FRAME}{FRAME}"),
        FRAME.replace("1 failed", "5 failed"),
        FRAME.replace("0 filtered out", "1 filtered out"),
        FRAME.replace("running 1 test", "running 0 tests"),
        FRAME.replace(
            "fixture::synthetic ... FAILED",
            "fixture::synthetic ... ignored",
        ),
    ] {
        assert_eq!(
            observe(&frame, RUN).unwrap().frame,
            Frame::NoCompleteBoundedFrame
        );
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
