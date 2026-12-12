use std::{env, path::PathBuf, process::ExitCode};

fn main() -> ExitCode {
    let args = env::args_os().skip(1).collect::<Vec<_>>();
    let (root, base) = match args.as_slice() {
        [flag, root] if flag == "--repo" && !root.is_empty() => (root, None),
        [flag, root, base_flag, base]
            if flag == "--repo"
                && !root.is_empty()
                && base_flag == "--base"
                && base.to_str().is_some() =>
        {
            (root, base.to_str())
        }
        _ => {
            eprintln!("usage: cockpit-retirement-policy --repo <checkout> [--base <commit>]");
            return ExitCode::from(2);
        }
    };
    match cockpit_verification::retirement_policy::audit(&PathBuf::from(root), base) {
        Ok(report) => {
            for issue in &report.findings {
                eprintln!(
                    "{}:{}: retired feature {}; use {}",
                    issue.path, issue.line, issue.feature, issue.replacement
                );
            }
            match serde_json::to_string(&report) {
                Ok(json) => println!("{json}"),
                Err(error) => {
                    eprintln!("{error}");
                    return ExitCode::FAILURE;
                }
            }
            if report.findings.is_empty() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
