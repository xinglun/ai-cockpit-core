use cockpit_repository::ordinary_successor_state::{
    OrdinarySuccessorState, read_direct_lineage_with_successor,
};
use std::{env, path::Path, process::ExitCode};

fn usage() -> ExitCode {
    eprintln!(
        "usage: cockpit-ordinary-lineage REPOSITORY PREDECESSOR REPOSITORY_ID SELECTED_RECOVERY"
    );
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    let (Some(root), Some(predecessor), Some(repository_id), Some(recovery), None) = (
        args.next(),
        args.next(),
        args.next(),
        args.next(),
        args.next(),
    ) else {
        return usage();
    };
    let (Some(predecessor), Some(repository_id)) = (predecessor.to_str(), repository_id.to_str())
    else {
        eprintln!("predecessor and repository ID must be UTF-8");
        return ExitCode::from(2);
    };
    match read_direct_lineage_with_successor(
        Path::new(&root),
        predecessor,
        repository_id,
        Path::new(&recovery),
    ) {
        Ok(state) => {
            let value = state.map(|(state, successor)| {
                let state = match state {
                    OrdinarySuccessorState::Pending => "pending",
                    OrdinarySuccessorState::Closed => "closed",
                    OrdinarySuccessorState::Retired => "retired",
                };
                (state, successor)
            });
            match serde_json::to_string(&value) {
                Ok(output) => {
                    println!("{output}");
                    ExitCode::SUCCESS
                }
                Err(error) => {
                    eprintln!("{error}");
                    ExitCode::FAILURE
                }
            }
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
