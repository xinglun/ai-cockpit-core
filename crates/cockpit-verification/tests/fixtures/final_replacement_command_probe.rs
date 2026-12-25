use std::{env, ffi::OsString, fs::OpenOptions, io::Write, path::Path};

fn main() {
    let mut argv = env::args_os();
    let launch = argv.next().expect("process name");
    let binary = Path::new(&launch).file_stem().expect("binary name");
    let args: Vec<_> = argv
        .map(|value| value.into_string().expect("UTF-8 args"))
        .collect();
    let record = env::var_os("ACCEPTANCE_PROBE_TRACE").expect("trace");
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(record)
        .expect("trace file");
    writeln!(file, "{}\t{}", binary.to_string_lossy(), args.join("\t")).expect("record probe call");
    match binary.to_str() {
        Some("ai-cockpit") => match args
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .as_slice()
        {
            ["--version"] => {
                if env::var_os("ACCEPTANCE_PROBE_FAIL_VERSION").is_some() {
                    eprintln!("synthetic version failure");
                    std::process::exit(19);
                }
                println!("ai-cockpit 0.0.0-fixture");
            }
            ["status", "--repo", repo] => {
                assert_eq!(
                    OsString::from(repo),
                    env::var_os("ACCEPTANCE_PROBE_REPOSITORY").expect("repository")
                );
                if env::var_os("ACCEPTANCE_PROBE_INVALID_STATUS").is_some() {
                    println!("not JSON");
                } else {
                    println!(r#"{{"repositoryId":"synthetic-repository"}}"#);
                    if env::var_os("ACCEPTANCE_PROBE_FAIL_STATUS").is_some() {
                        eprintln!("synthetic status failure");
                        std::process::exit(17);
                    }
                }
            }
            ["__reference-source-policy-regression"] => {
                println!("synthetic reference-source policy")
            }
            _ => panic!("unexpected runtime argv {args:?}"),
        },
        Some("cargo") => {
            if args[0] == "run" {
                assert_eq!(
                    &args[..args.len() - 1],
                    [
                        "run",
                        "--quiet",
                        "--locked",
                        "-p",
                        "cockpit-cli",
                        "--bin",
                        "cockpit-release",
                        "--",
                        "workflow-source-policy",
                        "--workflow",
                    ],
                );
                assert!(
                    Path::new(&args[args.len() - 1]).ends_with(".github/workflows/release.yml")
                );
                println!("synthetic release workflow policy");
                return;
            }
            assert_eq!(args[0], "test");
            assert_eq!(args[args.len() - 2..], ["--", "--test-threads=1"]);
            let test = args
                .windows(2)
                .find(|pair| pair[0] == "--test")
                .expect("test target")[1]
                .as_str();
            assert!(matches!(
                test,
                "conformance" | "adversarial_v2" | "performance_regression_gate" | "intelligence"
            ));
            if env::var("ACCEPTANCE_PROBE_FAIL").ok().as_deref() == Some(test) {
                println!("synthetic first line");
                eprintln!("synthetic\tfailure 測試");
                std::process::exit(13);
            }
            println!("synthetic {test}");
        }
        _ => panic!("unexpected binary {binary:?}"),
    }
}
