use std::fs::{self, OpenOptions};
use std::process::Command;
use std::time::Duration;

fn main() {
    let arguments = std::env::args_os().skip(1).collect::<Vec<_>>();
    let executable = std::env::current_exe().unwrap();
    let state = executable.parent().unwrap().to_path_buf();
    let repo = state.parent().unwrap().join("repo");
    let git = fs::read_to_string(state.join("real-git.txt")).unwrap();
    let checkpointed =
        fs::read_to_string(repo.join(".ai/work-items/active/WI-CLEANUP-DEADLINE.summary.json"))
            .is_ok_and(|summary| summary.contains("\"checkpointed\""));
    if checkpointed
        && arguments
            .windows(2)
            .any(|args| args[0] == "worktree" && args[1] == "list")
        && OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(state.join("entered"))
            .is_ok()
    {
        std::thread::sleep(Duration::from_secs(8));
        fs::write(state.join("completed"), b"unbounded").unwrap();
    }
    let status = Command::new(git).args(arguments).status().unwrap();
    std::process::exit(status.code().unwrap_or(1));
}
