#[path = "../../../../crates/cockpit-cli/src/windows_suite_aggregation.rs"]
mod windows_suite_aggregation;
#[path = "../../../../crates/cockpit-cli/src/zip_directory.rs"]
mod zip_directory;

fn main() {
    std::process::exit(windows_suite_aggregation::run(std::env::args_os().skip(1)));
}
