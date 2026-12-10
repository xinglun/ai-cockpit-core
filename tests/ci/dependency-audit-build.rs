use std::{env, fs, path::PathBuf, process::Command};

fn run() -> i32 {
    let Some(source) = env::args_os().nth(1).map(PathBuf::from) else {
        eprintln!("usage: dependency-audit-build <source>");
        return 2;
    };
    if !fs::symlink_metadata(source.join("Cargo.lock")).is_ok_and(|item| item.is_file()) {
        eprintln!("dependency audit incomplete: selected Cargo.lock must be a regular file");
        return 2;
    }
    match Command::new("cargo")
        .args([
            "build",
            "--locked",
            "--package",
            "cockpit-cli",
            "--bin",
            "ai-cockpit",
        ])
        .current_dir(source)
        .status()
    {
        Ok(status) => {
            #[cfg(unix)]
            {
                use std::os::unix::process::ExitStatusExt;
                if let Some(signal) = status.signal() {
                    return 128 + signal;
                }
            }
            status.code().unwrap_or(1)
        }
        Err(error) => {
            eprintln!("launch dependency audit build: {error}");
            if error.kind() == std::io::ErrorKind::NotFound {
                127
            } else {
                126
            }
        }
    }
}

fn main() {
    std::process::exit(run());
}
