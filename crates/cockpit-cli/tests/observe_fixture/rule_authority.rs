use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

const DRAFT: &[u8] = b"schema_version = 1\n[[rules]]\nid = \"local-rule\"\neffect = \"write\"\ntarget = \"fixture-data\"\nrestriction = \"deny\"\n";
const LOCAL_ASSERTION: &[u8] =
    br#"{"assurance":"enforced","projectRulesCanBeEnabled":true,"provider":"untrusted-fixture"}"#;
const OBSERVE_RPC: &[u8] = b"{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"tools/call\",\"params\":{\"name\":\"repository_observe\",\"arguments\":{}}}\n";

pub fn assert_local_governance_cannot_inject_launcher_authority(repo: &Path, bin: &str) {
    let attach = Command::new(bin)
        .args(["attach", "--repo"])
        .arg(repo)
        .output()
        .unwrap();
    assert!(attach.status.success(), "{:?}", attach.stderr);

    let state = repo.join(".ai/governance");
    fs::create_dir_all(&state).unwrap();
    fs::write(state.join("rules.toml"), DRAFT).unwrap();
    fs::write(state.join("host.json"), LOCAL_ASSERTION).unwrap();
    let status = || {
        let output = Command::new("git")
            .args(["status", "--porcelain=v1", "--untracked-files=all"])
            .current_dir(repo)
            .output()
            .unwrap();
        assert!(output.status.success(), "{:?}", output.stderr);
        output.stdout
    };
    let before = status();

    let output = Command::new(bin)
        .args(["observe", "--repo"])
        .arg(repo)
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    let cli: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();

    let mut process = Command::new(bin)
        .args(["mcp", "--repo"])
        .arg(repo)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    process
        .stdin
        .take()
        .unwrap()
        .write_all(OBSERVE_RPC)
        .unwrap();
    let output = process.wait_with_output().unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    let mcp: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(mcp["result"]["isError"], false);
    assert_eq!(
        cli["governanceAssurance"],
        mcp["result"]["structuredContent"]["governanceAssurance"]
    );
    assert_eq!(
        cli["governanceAssurance"],
        serde_json::json!({
            "assurance": "unsupported",
            "projectRulesCanBeEnabled": false,
            "protectedAction": {
                "disposition": "denied",
                "reason": "enforcement_unavailable",
                "nextAction": "use_enforced_path"
            }
        })
    );
    assert_eq!(status(), before);
    assert_eq!(fs::read(state.join("rules.toml")).unwrap(), DRAFT);
    assert_eq!(fs::read(state.join("host.json")).unwrap(), LOCAL_ASSERTION);
    assert_eq!(fs::read_dir(state).unwrap().count(), 2);
}
