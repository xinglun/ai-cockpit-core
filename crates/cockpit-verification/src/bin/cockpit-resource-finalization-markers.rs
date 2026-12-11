use cockpit_verification::resource_finalization_documents as policy;
use std::{env, path::Path, process::ExitCode};

fn main() -> ExitCode {
    let args = env::args_os().skip(1).collect::<Vec<_>>();
    let (root, current_documents) = match args.as_slice() {
        [scope, root] if scope == "--current-source-docs" => (root, true),
        [root] if root != "--current-source-docs" => (root, false),
        _ => {
            eprintln!(
                "usage: cockpit-resource-finalization-markers [--current-source-docs] <repository>"
            );
            return ExitCode::from(2);
        }
    };
    let root = Path::new(root);
    let result = if current_documents {
        policy::check_current_documents(root)
    } else {
        policy::check(root)
    };
    match result {
        Ok(()) => {
            if current_documents {
                println!(
                    "resource finalization current-source documents passed (static only; historical and dynamic checks excluded)"
                );
            } else {
                println!(
                    "resource finalization policy passed: tri-lingual closure boundary is present"
                );
            }
            ExitCode::SUCCESS
        }
        Err(report) => {
            eprint!("{report}");
            ExitCode::FAILURE
        }
    }
}
