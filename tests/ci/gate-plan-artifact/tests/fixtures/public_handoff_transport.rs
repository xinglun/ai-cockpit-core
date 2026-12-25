use std::{env, fs, io::Write, path::Path};

fn main() {
    let executable = env::args().next().unwrap();
    let program = Path::new(&executable)
        .file_name()
        .unwrap()
        .to_str()
        .unwrap();
    let args = env::args().skip(1).collect::<Vec<_>>();
    let root = std::path::PathBuf::from(env::var_os("GITHUB_WORKSPACE").unwrap());
    let commit = env::var("FIXTURE_COMMIT").unwrap();
    let event = |label: &str| {
        let mut log = fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(root.join("transport.log"))
            .unwrap();
        writeln!(log, "{label}").unwrap();
    };
    let option = |name: &str| args.windows(2).find(|pair| pair[0] == name).unwrap()[1].as_str();
    match program {
        "gh" => {
            assert_eq!(args, ["api", "repos/fixture/project/releases/tags/v1.2.3"]);
            event("gh");
            print!(
                "{}",
                fs::read_to_string(root.join("provider.json")).unwrap()
            );
        }
        "curl" => {
            let asset = args
                .last()
                .unwrap()
                .strip_prefix("https://github.com/fixture/project/releases/download/v1.2.3/")
                .unwrap();
            event(&format!("download {asset}"));
            std::io::stdout()
                .write_all(&fs::read(root.join("public").join(asset)).unwrap())
                .unwrap();
        }
        "git" => {
            assert_eq!(
                args,
                [
                    "ls-remote",
                    "origin",
                    "refs/tags/v1.2.3",
                    "refs/tags/v1.2.3^{}"
                ]
            );
            println!("{}\trefs/tags/v1.2.3", "b".repeat(40));
            println!("{commit}\trefs/tags/v1.2.3^{{}}");
        }
        "date" => println!("2026-01-01T00:00:00Z"),
        "cockpit-release" if args[0] == "verify-provider-release" => {
            let dist = Path::new(option("--dist"));
            assert_eq!(
                Path::new(option("--manifest")),
                dist.join("release-manifest.json")
            );
            assert!(Path::new(option("--release-json")).is_file());
            assert_eq!(option("--tag-commit"), commit);
            for asset in fs::read_to_string(root.join("expected-assets"))
                .unwrap()
                .lines()
            {
                let path = if asset == "ai-cockpit.rb" {
                    dist.join("Formula").join(asset)
                } else {
                    dist.join(asset)
                };
                assert!(path.is_file(), "{path:?}");
            }
            assert_eq!(
                fs::read(dist.join("windows-x64.zip")).unwrap(),
                b"windows-x64.zip"
            );
            event("verified");
            println!(r#"{{"providerReleaseId":17,"tag":"v1.2.3","commit":"{commit}"}}"#);
        }
        "cockpit-release" if args[0] == "handoff" => {
            event("handoff");
            fs::write(
                option("--output"),
                r#"{"release":{"providerReleaseId":17}}"#,
            )
            .unwrap();
        }
        _ => panic!("unexpected synthetic transport action"),
    }
}
