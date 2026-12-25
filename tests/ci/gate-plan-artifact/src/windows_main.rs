#[cfg(any(target_os = "windows", test))]
#[path = "../../../../crates/cockpit-verification/src/workflow_structure/test_git_environment.rs"]
mod test_git_environment;
#[path = "../../../../crates/cockpit-cli/src/windows_suite_aggregation.rs"]
mod windows_suite_aggregation;
use cockpit_release_platform_verifier::shared_lower_hex;
#[path = "../../../../crates/cockpit-cli/src/zip_directory.rs"]
mod zip_directory;

#[cfg(any(target_os = "windows", test))]
mod windows_local_slots;
#[cfg(any(target_os = "windows", test))]
#[path = "../../../../crates/cockpit-verification/src/workflow_structure/windows_native_checks.rs"]
mod windows_native_checks;
#[cfg(any(target_os = "windows", test))]
mod windows_native_runner;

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
    #[cfg(any(target_os = "windows", test))]
    if std::env::args_os().nth(1).as_deref()
        == Some(std::ffi::OsStr::new("--run-native-verification-diagnostic"))
    {
        if std::env::args_os().count() != 2 {
            eprintln!("native verification diagnostic does not accept command arguments");
            std::process::exit(2);
        }
        match windows_native_runner::run_diagnostic() {
            Ok(()) => std::process::exit(0),
            Err(error) => {
                eprintln!("{error:#}");
                std::process::exit(1);
            }
        }
    }
    std::process::exit(windows_suite_aggregation::run(std::env::args_os().skip(1)));
}

#[cfg(any(target_os = "windows", test))]
mod verification_diagnostic;
