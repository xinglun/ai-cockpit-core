use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

const RUNNER: &str = "CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER";

fn path(key: &str) -> PathBuf {
    PathBuf::from(env::var_os(key).unwrap_or_else(|| panic!("missing {key}")))
}

fn main() {
    let mut args = env::args_os();
    let program = args.next().unwrap();
    match Path::new(&program)
        .file_name()
        .and_then(|name| name.to_str())
    {
        Some("rustc") => match args.next().as_deref().and_then(|arg| arg.to_str()) {
            Some("-vV") => println!("host: x86_64-unknown-linux-gnu"),
            Some("--print") => println!("unix\ntarget_arch=\"x86_64\"\ntarget_os=\"linux\""),
            other => panic!("unexpected rustc fixture argument: {other:?}"),
        },
        Some("cargo") => {
            let argv = args
                .map(|arg| arg.into_string().unwrap())
                .collect::<Vec<_>>();
            let command_index = argv
                .iter()
                .position(|argument| matches!(argument.as_str(), "metadata" | "test"))
                .expect("Cargo fixture command");
            match argv[command_index].as_str() {
                "metadata" => {
                    assert_eq!(command_index, 0);
                    assert_eq!(
                        argv,
                        ["metadata", "--locked", "--format-version", "1", "--no-deps"]
                    );
                    std::io::stdout()
                        .write_all(&fs::read(path("PACKAGE_METADATA")).unwrap())
                        .unwrap();
                }
                "test" => {
                    let mut log = fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(path("PACKAGE_LOG"))
                        .unwrap();
                    writeln!(log, "{}", argv.join(" ")).unwrap();
                    assert_eq!(path(RUNNER), path("EXPECTED_RUNNER"));
                    assert!(
                        argv.windows(2)
                            .any(|part| { part == ["--target", "x86_64-unknown-linux-gnu"] })
                    );
                }
                other => panic!("unexpected Cargo fixture command: {other:?}"),
            }
        }
        Some(name) if name.starts_with("ordinary-hold-") => {
            fs::write(path("PROBE_STARTED"), b"started\n").unwrap();
            let deadline = Instant::now() + Duration::from_secs(8);
            while !path("PROBE_RELEASE").exists() {
                assert!(
                    Instant::now() < deadline,
                    "ordinary probe release timed out"
                );
                thread::sleep(Duration::from_millis(10));
            }
        }
        Some(name)
            if name.starts_with("ordinary-parallel-")
                || name.starts_with("cockpit_verification-")
                || name.starts_with("collaboration_scenario_matrix-") =>
        {
            fs::write(path("PROBE_STARTED"), b"started\n").unwrap();
        }
        name => panic!("unexpected benign probe: {name:?}"),
    }
}
