use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::thread;
use std::time::{Duration, Instant};

fn main() -> ExitCode {
    let args: Vec<_> = env::args().skip(1).collect();
    let mode = env::var("COVERAGE_CASE").unwrap();
    if args.first().map(String::as_str) == Some("metadata") {
        assert_eq!(
            args,
            ["metadata", "--locked", "--format-version", "1", "--no-deps"]
        );
        if let Some(call) = env::var_os("COVERAGE_METADATA_CALL") {
            fs::write(call, args.join("\t")).unwrap();
        }
        if mode == "metadata-failure" {
            eprintln!("fixture Cargo metadata failed");
            return ExitCode::from(42);
        }
        let path = env::var_os("COVERAGE_CURRENT_METADATA").unwrap();
        std::io::stdout()
            .lock()
            .write_all(&fs::read(path).unwrap())
            .unwrap();
        return ExitCode::SUCCESS;
    }
    let args = if env::var_os("COVERAGE_NATIVE_CARGO").is_some() || mode == "native-drain" {
        assert_eq!(args[0], "--config");
        assert!(args[1].starts_with("target.") && args[1].contains(".runner="));
        &args[2..]
    } else {
        &args[..]
    };
    assert_eq!(args.first().map(String::as_str), Some("test"));
    let package = &args[args.iter().position(|arg| arg == "-p").unwrap() + 1];
    let log = PathBuf::from(env::var_os("COVERAGE_CALLS").unwrap());
    let ready = log.with_extension("ready");
    if mode == "reverse" && package == "package-a" {
        let start = Instant::now();
        while !ready.exists() {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "second worker did not run"
            );
            thread::sleep(Duration::from_millis(10));
        }
    }
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log)
        .unwrap()
        .write_all(format!("{}\n", args.join("\t")).as_bytes())
        .unwrap();
    if mode == "reverse" && package == "package-b" {
        fs::write(ready, []).unwrap();
    }
    if mode == "sleep" {
        thread::sleep(Duration::from_secs(6));
    }
    if matches!(mode.as_str(), "drain" | "native-drain") {
        let running = log.with_extension("running");
        if package == "package-a" {
            let start = Instant::now();
            while !running.exists() {
                if start.elapsed() > Duration::from_secs(5) {
                    return ExitCode::from(19);
                }
                thread::sleep(Duration::from_millis(10));
            }
            return ExitCode::from(17);
        }
        fs::write(running, std::process::id().to_string()).unwrap();
        thread::sleep(Duration::from_millis(200));
        fs::write(log.with_extension("finished"), []).unwrap();
    }
    if package == "package-a" && mode == "diagnostic" {
        eprintln!("test oversized_reference_inventory_uses_its_strict_conformance_gate ... FAILED");
        eprintln!("assertion failed: package fixture failure");
        return ExitCode::from(17);
    }
    if package == "package-a" && mode == "failure" {
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
