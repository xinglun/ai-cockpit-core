use serde_json::{Value, json};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
    process::{Command, Output},
};

const IDS: [&str; 3] = [
    "fixture_a_prior_pass",
    "fixture_b_repairable",
    "fixture_c_dependent",
];

#[test]
#[ignore = "subprocess fixture"]
fn record_attempt() {
    OpenOptions::new()
        .create(true)
        .append(true)
        .open("target/attempts")
        .unwrap()
        .write_all(b"x")
        .unwrap();
}

#[test]
#[ignore = "subprocess fixture"]
fn require_repair() {
    assert!(
        Path::new("target/repaired").is_file(),
        "fixture requires repair"
    );
}

#[test]
#[ignore = "subprocess fixture"]
fn record_dependent() {
    fs::write("target/dependent", []).unwrap();
}

fn git(repo: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(repo)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
}

pub(super) fn run(repo: &Path, label: &str) -> (Output, Value) {
    run_with_timeout(repo, label, "30")
}

pub(super) fn run_with_timeout(repo: &Path, label: &str, timeout: &str) -> (Output, Value) {
    let report = format!("target/{label}/gates.json");
    let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
    command
        .args(["local-gates", "--repo"])
        .arg(repo)
        .args([
            "--manifest",
            "tests/ci/repository_gate_manifest.json",
            "--base",
            "HEAD~1",
            "--report",
            &report,
            "--result",
            &format!("target/{label}/result.json"),
            "--timeout-seconds",
            timeout,
        ])
        .current_dir(repo);
    let output = command.output().unwrap();
    let report = fs::read(repo.join(report))
        .unwrap_or_else(|error| panic!("read gate report: {error}; {output:?}"));
    (output, serde_json::from_slice(&report).unwrap())
}

pub(super) struct Fixture(tempfile::TempDir);

impl Fixture {
    pub(super) fn new(gates: Value) -> Self {
        let fixture = tempfile::tempdir().unwrap();
        let repo = fixture.path();
        git(repo, &["init", "-q", "--template="]);
        git(repo, &["config", "user.name", "Manifest Fixture"]);
        git(repo, &["config", "user.email", "fixture@example.invalid"]);
        fs::write(repo.join(".gitignore"), "/target/\n").unwrap();
        let manifest = repo.join("tests/ci/repository_gate_manifest.json");
        fs::create_dir_all(manifest.parent().unwrap()).unwrap();
        let mut input: Value = serde_json::from_str(include_str!(
            "../../../../tests/ci/repository_gate_manifest.json"
        ))
        .unwrap();
        input["gates"] = gates;
        fs::write(manifest, serde_json::to_vec(&input).unwrap()).unwrap();
        fs::write(repo.join("Cargo.toml"), "[workspace]\n# before\n").unwrap();
        git(repo, &["add", "."]);
        git(repo, &["commit", "-qm", "base"]);
        fs::write(repo.join("Cargo.toml"), "[workspace]\n# after\n").unwrap();
        git(repo, &["commit", "-qam", "candidate"]);

        Self(fixture)
    }

    pub(super) fn path(&self) -> &Path {
        self.0.path()
    }
}

#[test]
fn portable_native_manifest_retry_reruns_gates_and_preserves_route() {
    let test_binary = std::env::current_exe().unwrap();
    let commands = ["record_attempt", "require_repair", "record_dependent"];
    let gates = json!(
        IDS.iter()
            .enumerate()
            .map(|(index, id)| {
                json!({
                    "category": "fixture", "id": id, "minimumProfile": "light",
                    "impactInputs": ["**"], "dependsOn": &IDS[index.saturating_sub(1)..index],
                    "command": [test_binary.to_str().unwrap(), "--exact",
                        &format!("manifest_native_retry::{}", commands[index]), "--ignored"],
                })
            })
            .collect::<Vec<_>>()
    );
    let fixture = Fixture::new(gates);
    let repo = fixture.path();
    let (output, first) = run(repo, "first");
    assert_eq!(output.status.code(), Some(1), "{output:?}\n{first}");
    assert_eq!(first["state"], "failed");
    assert_eq!(first["launchedGateIds"], json!(&IDS[..2]));
    assert_eq!(first["reusedGateIds"], json!([]));
    assert_eq!(first["gates"].as_array().unwrap().len(), IDS.len());
    for (index, state) in ["passed", "failed", "blocked"].into_iter().enumerate() {
        assert_eq!(first["gates"][index]["id"], IDS[index]);
        assert_eq!(first["gates"][index]["state"], state);
    }
    assert_eq!(first["gates"][2]["blockedBy"], json!([IDS[1]]));
    assert_eq!(fs::read(repo.join("target/attempts")).unwrap(), b"x");
    assert!(!repo.join("target/dependent").exists());

    fs::write(repo.join("target/repaired"), []).unwrap();
    let (output, second) = run(repo, "second");
    assert_eq!(output.status.code(), Some(0), "{output:?}\n{second}");
    assert_eq!(second["state"], "passed");
    assert_eq!(second["launchedGateIds"], json!(IDS));
    assert_eq!(second["reusedGateIds"], json!([]));
    let digest = first["route"]["receiptDigest"].as_str().unwrap();
    assert!(digest.starts_with("sha256:"));
    assert_eq!(second["route"]["receiptDigest"], digest);
    assert_eq!(fs::read(repo.join("target/attempts")).unwrap(), b"xx");
    assert!(repo.join("target/dependent").is_file());
}
