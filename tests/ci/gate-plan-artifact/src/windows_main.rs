#[path = "../../../../crates/cockpit-cli/src/windows_suite_aggregation.rs"]
mod windows_suite_aggregation;
#[path = "../../../../crates/cockpit-cli/src/zip_directory.rs"]
mod zip_directory;

#[cfg(any(target_os = "windows", test))]
mod windows_local_slots;
#[cfg(any(target_os = "windows", test))]
#[path = "../../../../crates/cockpit-verification/src/workflow_structure/windows_native_checks.rs"]
mod windows_native_checks;
#[cfg(any(target_os = "windows", test))]
mod windows_native_runner;

#[cfg(any(target_os = "windows", test))]
#[path = "../../../../crates/cockpit-evidence/src/cargo_suite_evidence.rs"]
pub mod cargo_suite_evidence;

#[cfg(target_os = "windows")]
#[path = "../../../../crates/cockpit-verification/src/execution/windows_owned_process.rs"]
pub mod windows_owned_process;

fn main() {
    #[cfg(any(target_os = "windows", test))]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--run-local-suites")) {
        if std::env::args_os().count() != 2 {
            eprintln!("Windows local native suite runner does not accept additional arguments");
            std::process::exit(2);
        }
        match windows_native_runner::run() {
            Ok(()) => std::process::exit(0),
            Err(error) => {
                eprintln!("{error:#}");
                std::process::exit(1);
            }
        }
    }
    #[cfg(target_os = "windows")]
    if std::env::args_os().nth(1).as_deref()
        == Some(std::ffi::OsStr::new("--observe-native-test-only"))
    {
        let args: Vec<_> = std::env::args_os().skip(2).collect();
        let [repository, scratch, head, tree, suite_budget_seconds] = args.as_slice() else {
            eprintln!(
                "test-only observation requires repository, scratch, exact head/tree and reviewed Windows suite budget"
            );
            std::process::exit(2);
        };
        let (Some(head), Some(tree)) = (head.to_str(), tree.to_str()) else {
            std::process::exit(2);
        };
        let Some(seconds) = suite_budget_seconds
            .to_str()
            .and_then(|value| value.parse::<u64>().ok())
        else {
            eprintln!(
                "test-only Windows suite budget must be a positive integer number of seconds"
            );
            std::process::exit(2);
        };
        let marker = std::sync::atomic::AtomicI32::new(i32::MAX);
        match windows_native_runner::observe_test_only(
            std::path::Path::new(repository),
            std::path::Path::new(scratch),
            head,
            tree,
            seconds,
            &marker,
        ) {
            Ok(()) => std::process::exit(0),
            Err(error) => {
                eprintln!("{error:#}");
                let observed = marker.load(std::sync::atomic::Ordering::Relaxed);
                let code = if windows_native_checks::suite_failure::Failure::decode(observed)
                    .and_then(windows_native_checks::suite_failure::Failure::line)
                    .is_some()
                {
                    observed
                } else {
                    1
                };
                std::process::exit(code);
            }
        }
    }
    std::process::exit(windows_suite_aggregation::run(std::env::args_os().skip(1)));
}
