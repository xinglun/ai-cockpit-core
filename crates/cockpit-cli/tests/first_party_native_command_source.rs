use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

const NATIVE_MANIFEST: &str = r#"{"schemaVersion":1,"gates":[{"id":"fixture","category":"ci","command":["cargo","test"],"minimumProfile":"light"}],"pathProfiles":{"light":[],"standard":[],"strict":[]},"profileOrder":["light","standard","strict"],"releaseOwnedPatterns":[],"stageFloors":{},"unknownProfile":"light"}"#;
const PROBE_PATH: &str = "crates/cockpit-cli/src/fixture_probe.rs";
const DIRECT_SOURCE: &str = r#"pub fn fixture_probe() {
    let _ = std::process::Command::new("sh").arg("--version").output();
}
"#;

struct Fixture(PathBuf);

impl Fixture {
    fn new(core: bool) -> Self {
        static INDEX: AtomicUsize = AtomicUsize::new(0);
        let directory = std::env::temp_dir().join(format!(
            "cockpit-native-policy-{}-{}",
            std::process::id(),
            INDEX.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&directory).expect("create isolated synthetic Git tree");
        let fixture = Self(directory);
        fixture.git(&["init", "-q", "--template="]);
        if core {
            fixture.write("crates/cockpit-cli/Cargo.toml", "");
            fixture.write("crates/cockpit-verification/Cargo.toml", "");
            fixture.write("tests/ci/repository_gate_manifest.json", NATIVE_MANIFEST);
        }
        fixture.write("src/lib.rs", "pub fn base() {}\n");
        fixture.commit("synthetic policy base");
        fixture
    }

    fn git(&self, args: &[&str]) -> String {
        let output = Command::new("git")
            .current_dir(&self.0)
            .args([
                "-c",
                "user.name=Synthetic Policy Test",
                "-c",
                "user.email=policy@example.invalid",
                "-c",
                "core.hooksPath=.git/no-fixture-hooks",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .output()
            .expect("run only Git on the synthetic tree");
        assert!(output.status.success(), "{args:?}: {output:?}");
        String::from_utf8(output.stdout).expect("Git stdout")
    }

    fn write(&self, relative: &str, bytes: &str) {
        let path = self.0.join(relative);
        fs::create_dir_all(path.parent().expect("fixture file parent")).expect("fixture parent");
        fs::write(path, bytes).expect("write inert fixture source");
    }

    fn commit(&self, message: &str) -> String {
        self.git(&["add", "--all", "--", "."]);
        self.git(&["commit", "-qm", message]);
        self.git(&["rev-parse", "HEAD"]).trim().to_owned()
    }

    fn policy(&self, base: &str, head: &str) -> Output {
        assert!(!self.0.join("target").exists());
        let result = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(["__first-party-script-policy", "--repo"])
            .arg(Path::new(&self.0))
            .args(["--base", base, "--head", head])
            .output()
            .expect("run only the actual compiled source-policy reader");
        assert!(!self.0.join("target").exists());
        assert_eq!(self.git(&["rev-parse", "HEAD"]).trim(), head);
        assert!(self.git(&["status", "--porcelain"]).is_empty());
        result
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn directly_selected_first_party_interpreter_is_rejected_when_new_or_inherited() {
    let fixture = Fixture::new(true);
    let base = fixture.git(&["rev-parse", "HEAD"]).trim().to_owned();
    fixture.write(PROBE_PATH, DIRECT_SOURCE);
    let changed = fixture.commit("direct interpreter syntax as committed test data");
    let fresh = fixture.policy(&base, &changed);
    fixture.write("docs/control.md", "Unrelated benign documentation.\n");
    let inherited = fixture.commit("leave the direct interpreter source unchanged");
    let unchanged = fixture.policy(&changed, &inherited);

    assert_eq!(
        [fresh.status.code(), unchanged.status.code()],
        [Some(1), Some(1)],
        "expected new and inherited committed source to be denied: {fresh:?} {unchanged:?}"
    );
    for (case, result) in [("new", fresh), ("inherited", unchanged)] {
        let diagnostic = String::from_utf8_lossy(&result.stderr);
        assert!(diagnostic.contains(PROBE_PATH), "{case}: {diagnostic}");
        assert!(
            diagnostic.contains("first-party interpreter launch"),
            "{case}: {diagnostic}"
        );
    }
}

#[test]
fn exact_std_import_and_literal_path_are_rejected() {
    let fixture = Fixture::new(true);
    let base = fixture.git(&["rev-parse", "HEAD"]).trim().to_owned();
    fixture.write(
        PROBE_PATH,
        r#"use std::process::Command;

pub fn fixture_probe() {
    let _ = Command::new(r"/usr/bin/python3").arg("--version").status();
    let _ = Command::new(r"C:\Program Files\PowerShell\7\pwsh.exe").arg("--version").spawn();
}
"#,
    );
    let head = fixture.commit("an exact standard import and a literal interpreter as source data");
    let result = fixture.policy(&base, &head);
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    let diagnostic = String::from_utf8_lossy(&result.stderr);
    assert!(
        diagnostic.contains("first-party interpreter launch"),
        "{diagnostic}"
    );
    assert!(diagnostic.contains(PROBE_PATH), "{diagnostic}");
    assert!(diagnostic.contains("python3"), "{diagnostic}");
    assert!(diagnostic.contains("pwsh"), "{diagnostic}");
}

#[test]
fn a_same_named_nonstandard_command_is_not_a_std_process_launch() {
    let fixture = Fixture::new(true);
    let base = fixture.git(&["rev-parse", "HEAD"]).trim().to_owned();
    fixture.write(
        PROBE_PATH,
        r#"mod parser {
    pub struct Command;
    impl Command {
        pub fn new(_: &str) -> Self { Self }
        pub fn status(self) -> bool { true }
    }
}
use parser::Command;

pub fn fixture_probe() {
    let _ = Command::new("sh").status();
}
"#,
    );
    let head = fixture.commit("ordinary parser with the same type name as std");
    let result = fixture.policy(&base, &head);
    assert!(result.status.success(), "{result:?}");
}

#[test]
fn a_raw_std_shadow_is_local_but_an_absolute_standard_path_is_not() {
    let fixture = Fixture::new(true);
    let base = fixture.git(&["rev-parse", "HEAD"]).trim().to_owned();
    let local = r#"mod r#std {
    pub mod process {
        pub struct Command;
        impl Command {
            pub fn new(_: &str) -> Self { Self }
            pub fn status(self) -> bool { true }
        }
    }
}

pub fn local_fixture() {
    let _ = std::process::Command::new("sh").status();
}
"#;
    fixture.write(PROBE_PATH, local);
    let local_head = fixture.commit("raw identifier spells a local std shadow");
    let local_result = fixture.policy(&base, &local_head);
    assert!(local_result.status.success(), "{local_result:?}");

    let absolute = r#"
pub fn standard_fixture() {
    let _ = ::r#std::process::r#Command::new("sh").r#status();
}
"#;
    fixture.write(PROBE_PATH, &format!("{local}{absolute}"));
    let standard_head = fixture.commit("absolute standard library path remains a real launch");
    let real_result = fixture.policy(&local_head, &standard_head);
    assert_eq!(real_result.status.code(), Some(1), "{real_result:?}");
    let diagnostic = String::from_utf8_lossy(&real_result.stderr);
    assert!(
        diagnostic.contains("first-party interpreter launch"),
        "{diagnostic}"
    );
    assert!(
        diagnostic.contains(&format!("{PROBE_PATH} (sh)")),
        "{diagnostic}"
    );
}

#[test]
fn inert_interpreter_syntax_and_dynamic_target_program_are_not_first_party_selection() {
    let fixture = Fixture::new(true);
    let base = fixture.git(&["rev-parse", "HEAD"]).trim().to_owned();
    fixture.write(
        PROBE_PATH,
        &format!("pub const NEGATIVE_RUST_SOURCE: &str = {DIRECT_SOURCE:?};\n"),
    );
    fixture.write(
        "tests/fixtures/negative-plan.json",
        r#"{"program":"sh","args":["--version"]}"#,
    );
    let inert = fixture.commit("negative source and plan are quoted data");
    let result = fixture.policy(&base, &inert);
    assert!(result.status.success(), "{result:?}");
    fixture.write(
        "crates/cockpit-verification/src/forwarding.rs",
        r#"pub fn forward(program: &std::ffi::OsStr) {
    let _ = std::process::Command::new(program).status();
}
"#,
    );
    let forwarding = fixture.commit("runtime-supplied program remains owned by target admission");
    let result = fixture.policy(&base, &forwarding);
    assert!(result.status.success(), "{result:?}");
}

#[test]
fn dynamic_target_policy_does_not_reclassify_external_rust_repositories() {
    let fixture = Fixture::new(false);
    let base = fixture.git(&["rev-parse", "HEAD"]).trim().to_owned();
    fixture.write("src/fixture_probe.rs", DIRECT_SOURCE);
    let head = fixture.commit("external repository sample ownership");
    let result = fixture.policy(&base, &head);
    assert!(result.status.success(), "{result:?}");
}
