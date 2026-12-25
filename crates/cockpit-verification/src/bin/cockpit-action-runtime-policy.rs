use cockpit_verification::action_runtime_policy::check_action_runtime_policy_regression;
use std::{env, path::Path, process::ExitCode};

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    let (Some(repo), None) = (args.next(), args.next()) else {
        eprintln!("usage: cockpit-action-runtime-policy REPO");
        return ExitCode::from(2);
    };
    match check_action_runtime_policy_regression(Path::new(&repo)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("action runtime policy failure: {error:#}");
            ExitCode::FAILURE
        }
    }
}
