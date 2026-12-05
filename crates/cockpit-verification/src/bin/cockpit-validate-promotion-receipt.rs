use cockpit_verification::promotion_receipt::validate;
use std::{env, path::Path, process::ExitCode};

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    let (Some(path), Some(expected), None) = (args.next(), args.next(), args.next()) else {
        eprintln!("usage: cockpit-validate-promotion-receipt PATH EXPECTED_ROUTE_DIGEST");
        return ExitCode::FAILURE;
    };
    let path = Path::new(&path);
    let Some(expected) = expected.to_str() else {
        eprintln!(
            "{}: promotion receipt route identity is stale",
            path.display()
        );
        return ExitCode::FAILURE;
    };
    match validate(path, expected) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
