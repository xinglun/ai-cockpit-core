#[cfg(unix)]
use super::{
    CompositionBinding, CompositionCommand, CompositionIdentity, CompositionInput, Digest,
    observed_node_identity, resolve_executable,
};
use super::{
    observe_runtime_toolchain_digest, parse_rustup_default_toolchain, parse_rustup_settings,
    resolve_rustup_toolchain_directory, rustup_toolchain_name_for_host,
};
#[cfg(unix)]
use cockpit_protocol::RuntimeCapabilityBinding;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DIRECTORY: AtomicU64 = AtomicU64::new(0);

struct TestDirectory(PathBuf);

impl TestDirectory {
    fn new() -> Self {
        let sequence = NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "cockpit-rustup-host-test-{}-{sequence}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create Rustup test directory");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn rustc_file_name() -> &'static str {
    if cfg!(windows) { "rustc.exe" } else { "rustc" }
}

fn rustc_path(toolchain: &Path) -> PathBuf {
    toolchain.join("bin").join(rustc_file_name())
}

fn rustup_fixture(
    settings: &str,
    toolchains: &[(&str, &[u8])],
) -> (TestDirectory, PathBuf, PathBuf, BTreeMap<String, String>) {
    let root = TestDirectory::new();
    let home = root.path().join("home");
    let cargo_home = root.path().join("cargo");
    let rustup_home = root.path().join("rustup");
    let worktree = root.path().join("worktree");
    fs::create_dir_all(&home).expect("create fake home");
    fs::create_dir_all(&cargo_home).expect("create fake Cargo home");
    fs::create_dir_all(&rustup_home).expect("create fake Rustup home");
    fs::create_dir_all(&worktree).expect("create fake worktree");
    fs::write(rustup_home.join("settings.toml"), settings).expect("write fake settings");
    for (name, compiler) in toolchains {
        let toolchain = rustup_home.join("toolchains").join(name);
        fs::create_dir_all(toolchain.join("bin")).expect("create fake bin directory");
        fs::create_dir_all(toolchain.join("lib/rustlib")).expect("create fake rustlib directory");
        fs::write(rustc_path(&toolchain), compiler).expect("write fake compiler");
        fs::write(toolchain.join("lib/rustlib/components"), b"rustc\n")
            .expect("write fake components");
        fs::write(toolchain.join("lib/rustlib/manifest-host"), b"manifest\n")
            .expect("write fake manifest");
    }
    let environment = BTreeMap::from([
        ("HOME".into(), home.to_string_lossy().into_owned()),
        (
            "CARGO_HOME".into(),
            cargo_home.to_string_lossy().into_owned(),
        ),
        (
            "RUSTUP_HOME".into(),
            rustup_home.to_string_lossy().into_owned(),
        ),
    ]);
    (root, worktree, rustup_home, environment)
}

fn runtime_settings(host: &str, channel: &str) -> String {
    format!(
        "version = 12\ndefault_host_tuple = \"{host}\"\ndefault_toolchain = \"{channel}\"\nprofile = \"minimal\"\n[overrides]\n"
    )
}

#[test]
fn default_host_tuple_is_supported() {
    let settings = br#"
version = 12
default_host_tuple = "x86_64-unknown-linux-gnu"
default_toolchain = "stable"
profile = "minimal"
[overrides]
"#;

    assert_eq!(
        parse_rustup_default_toolchain(settings).as_deref(),
        Some("stable")
    );
}

#[test]
fn default_host_triple_alias_is_supported() {
    let settings = br#"
version = 12
default_host_triple = "x86_64-unknown-linux-gnu"
default_toolchain = "stable"
profile = "minimal"
[overrides]
"#;

    assert_eq!(
        parse_rustup_default_toolchain(settings).as_deref(),
        Some("stable")
    );
}

#[test]
fn explicit_host_channel_does_not_require_default_host_metadata() {
    let channel = "stable-x86_64-unknown-linux-gnu";
    let settings = format!(
        "version = 12\ndefault_toolchain = \"{channel}\"\nprofile = \"minimal\"\n[overrides]\n"
    );
    let parsed = parse_rustup_settings(settings.as_bytes())
        .expect("an explicit toolchain host makes default host metadata optional");
    assert_eq!(parsed.default_host_tuple, None);
    assert_eq!(
        rustup_toolchain_name_for_host(channel, None).as_deref(),
        Some(channel),
        "a validated explicit host suffix must be used as written"
    );

    let (_root, worktree, rustup_home, environment) =
        rustup_fixture(&settings, &[(channel, b"explicit host rustc")]);
    assert_eq!(
        resolve_rustup_toolchain_directory(&rustup_home, channel).as_deref(),
        Some(channel),
        "the full host suffix resolves to its exact installed directory"
    );
    #[cfg(unix)]
    assert!(observe_runtime_toolchain_digest(&worktree, &environment).is_some());
    #[cfg(not(unix))]
    assert_eq!(
        observe_runtime_toolchain_digest(&worktree, &environment),
        None
    );
}

#[test]
fn short_channel_without_default_host_remains_unresolvable() {
    let settings =
        "version = 12\ndefault_toolchain = \"stable\"\nprofile = \"minimal\"\n[overrides]\n";
    assert!(
        parse_rustup_settings(settings.as_bytes()).is_some(),
        "default host is optional metadata even when the selected channel is short"
    );
    assert_eq!(rustup_toolchain_name_for_host("stable", None), None);

    let (_root, worktree, _rustup_home, environment) = rustup_fixture(
        settings,
        &[
            ("stable", b"unqualified rustc"),
            ("stable-x86_64-unknown-linux-gnu", b"qualified rustc"),
        ],
    );
    assert_eq!(
        observe_runtime_toolchain_digest(&worktree, &environment),
        None,
        "a short channel cannot infer a host from installed directories"
    );
}

#[test]
fn duplicate_known_settings_keys_are_rejected() {
    let settings = br#"
version = 12
default_toolchain = "stable"
profile = "minimal"
profile = "default"
[overrides]
"#;

    assert_eq!(parse_rustup_default_toolchain(settings), None);
}

#[test]
fn unique_toolchain_prefix_does_not_prove_host_identity() {
    let rustup_home = TestDirectory::new();
    fs::create_dir_all(
        rustup_home
            .path()
            .join("toolchains/stable-aarch64-apple-darwin"),
    )
    .expect("create a toolchain for a different host");

    assert_eq!(
        resolve_rustup_toolchain_directory(rustup_home.path(), "stable"),
        None
    );
}

#[test]
fn malformed_host_tuple_is_rejected() {
    let settings = br#"
version = 12
default_host_tuple = "not-a-triple"
default_toolchain = "stable"
profile = "minimal"
[overrides]
"#;

    assert!(parse_rustup_settings(settings).is_none());
}

#[test]
fn duplicate_host_keys_and_alias_conflicts_are_rejected() {
    let duplicate = br#"
version = 12
default_host_tuple = "x86_64-unknown-linux-gnu"
default_host_tuple = "x86_64-unknown-linux-gnu"
default_toolchain = "stable"
profile = "minimal"
[overrides]
"#;
    let alias_conflict = br#"
version = 12
default_host_tuple = "x86_64-unknown-linux-gnu"
default_host_triple = "x86_64-unknown-linux-gnu"
default_toolchain = "stable"
profile = "minimal"
[overrides]
"#;

    assert!(parse_rustup_settings(duplicate).is_none());
    assert!(parse_rustup_settings(alias_conflict).is_none());
}

#[test]
fn unknown_keys_and_nonempty_overrides_remain_fail_closed() {
    let unknown_key = br#"
version = 12
default_host_tuple = "x86_64-unknown-linux-gnu"
default_toolchain = "stable"
profile = "minimal"
unexpected = "value"
[overrides]
"#;
    let nonempty_overrides = br#"
version = 12
default_host_tuple = "x86_64-unknown-linux-gnu"
default_toolchain = "stable"
profile = "minimal"
[overrides]
"/workspace" = "nightly"
"#;

    assert!(parse_rustup_settings(unknown_key).is_none());
    assert!(parse_rustup_settings(nonempty_overrides).is_none());
}

#[test]
fn explicit_toolchain_host_can_differ_from_settings_host() {
    let explicit_channel = "stable-x86_64-pc-windows-msvc";
    let settings = runtime_settings("x86_64-unknown-linux-gnu", explicit_channel);
    assert_eq!(
        rustup_toolchain_name_for_host(explicit_channel, Some("x86_64-unknown-linux-gnu"),)
            .as_deref(),
        Some(explicit_channel),
        "the explicit host is authoritative even when Rustup has another default host"
    );
    let (_root, worktree, rustup_home, environment) = rustup_fixture(
        &settings,
        &[
            (explicit_channel, b"explicit Windows rustc"),
            ("stable-x86_64-unknown-linux-gnu", b"default Linux rustc"),
        ],
    );
    assert_eq!(
        resolve_rustup_toolchain_directory(&rustup_home, explicit_channel).as_deref(),
        Some(explicit_channel),
        "a different configured default host does not redirect explicit selection"
    );

    #[cfg(unix)]
    {
        let selected = observe_runtime_toolchain_digest(&worktree, &environment)
            .expect("explicit host-qualified toolchain is observable");
        fs::write(
            rustc_path(&rustup_home.join("toolchains/stable-x86_64-unknown-linux-gnu")),
            b"changed default Linux rustc",
        )
        .expect("change the unselected default-host toolchain");
        assert_eq!(
            observe_runtime_toolchain_digest(&worktree, &environment),
            Some(selected.clone()),
            "the different configured default host must not affect explicit selection"
        );
        fs::write(
            rustc_path(&rustup_home.join("toolchains").join(explicit_channel)),
            b"changed explicit Windows rustc",
        )
        .expect("change the explicitly selected toolchain");
        assert_ne!(
            observe_runtime_toolchain_digest(&worktree, &environment),
            Some(selected),
            "selected toolchain bytes remain part of the identity"
        );
    }
    #[cfg(not(unix))]
    assert_eq!(
        observe_runtime_toolchain_digest(&worktree, &environment),
        None
    );
}

#[cfg(unix)]
#[test]
fn short_toolchain_selects_only_the_configured_host_directory() {
    let settings = runtime_settings("x86_64-unknown-linux-gnu", "stable");
    let (_root, worktree, rustup_home, environment) = rustup_fixture(
        &settings,
        &[
            ("stable-x86_64-unknown-linux-gnu", b"linux rustc"),
            ("stable-x86_64-pc-windows-msvc", b"windows rustc"),
        ],
    );
    let selected = observe_runtime_toolchain_digest(&worktree, &environment)
        .expect("host-qualified Linux toolchain is observable");

    fs::write(
        rustc_path(&rustup_home.join("toolchains/stable-x86_64-pc-windows-msvc")),
        b"changed Windows rustc",
    )
    .expect("change the unselected Windows toolchain");
    assert_eq!(
        observe_runtime_toolchain_digest(&worktree, &environment),
        Some(selected.clone()),
        "an unselected host toolchain must not affect the selected identity"
    );

    fs::write(
        rustc_path(&rustup_home.join("toolchains/stable-x86_64-unknown-linux-gnu")),
        b"changed Linux rustc",
    )
    .expect("change the selected Linux toolchain");
    assert_ne!(
        observe_runtime_toolchain_digest(&worktree, &environment),
        Some(selected),
        "the selected toolchain bytes are part of the identity"
    );
}

#[cfg(not(unix))]
#[test]
fn short_toolchain_selects_only_the_configured_host_directory() {
    let settings = runtime_settings("x86_64-unknown-linux-gnu", "stable");
    let (_root, worktree, rustup_home, environment) = rustup_fixture(
        &settings,
        &[
            ("stable-x86_64-unknown-linux-gnu", b"linux rustc"),
            ("stable-x86_64-pc-windows-msvc", b"windows rustc"),
        ],
    );
    let selected = rustup_toolchain_name_for_host("stable", Some("x86_64-unknown-linux-gnu"))
        .expect("short channel is qualified only by the configured host");
    assert_eq!(selected, "stable-x86_64-unknown-linux-gnu");
    assert!(rustc_path(&rustup_home.join("toolchains").join(&selected)).is_file());
    assert_eq!(
        resolve_rustup_toolchain_directory(&rustup_home, &selected).as_deref(),
        Some(selected.as_str()),
        "resolution is exact and does not use a prefix match"
    );
    assert_eq!(
        observe_runtime_toolchain_digest(&worktree, &environment),
        None,
        "non-Unix hosts remain fail-closed for reusable runtime identity"
    );
}

#[test]
fn missing_settings_file_remains_unknown() {
    let settings = runtime_settings("x86_64-unknown-linux-gnu", "stable");
    let (_root, worktree, rustup_home, environment) = rustup_fixture(
        &settings,
        &[("stable-x86_64-unknown-linux-gnu", b"linux rustc")],
    );
    fs::remove_file(rustup_home.join("settings.toml")).expect("remove settings");

    assert_eq!(
        observe_runtime_toolchain_digest(&worktree, &environment),
        None
    );
}

#[cfg(unix)]
#[test]
fn symlinked_settings_file_remains_unknown() {
    let settings = runtime_settings("x86_64-unknown-linux-gnu", "stable");
    let (root, worktree, rustup_home, environment) = rustup_fixture(
        &settings,
        &[("stable-x86_64-unknown-linux-gnu", b"linux rustc")],
    );
    let target = root.path().join("outside-settings.toml");
    fs::write(&target, settings).expect("write external settings target");
    fs::remove_file(rustup_home.join("settings.toml")).expect("remove regular settings");
    std::os::unix::fs::symlink(&target, rustup_home.join("settings.toml"))
        .expect("create settings symlink");

    assert_eq!(
        observe_runtime_toolchain_digest(&worktree, &environment),
        None
    );
}

#[cfg(unix)]
#[test]
fn identical_node_inputs_reuse_but_host_config_and_toolchain_changes_do_not() {
    let settings = runtime_settings("x86_64-unknown-linux-gnu", "stable");
    let (root, worktree, rustup_home, mut environment) = rustup_fixture(
        &settings,
        &[("stable-x86_64-unknown-linux-gnu", b"linux rustc")],
    );
    environment.insert("PATH".into(), "/usr/bin:/bin".into());
    let command = CompositionCommand {
        node_id: "compile".into(),
        program: "true".into(),
        args: Vec::new(),
        depends_on: Vec::new(),
        environment: BTreeMap::new(),
        input_paths: Vec::new(),
        covered_scenarios: Vec::new(),
        covered_constraints: Vec::new(),
    };
    let revision = "a".repeat(40);
    let digest = Digest::sha256_bytes(b"composition-test");
    let input = CompositionInput {
        repository_root: worktree.clone(),
        state_dir: root.path().join("state"),
        binding: CompositionBinding {
            schema_version: 1,
            repository_id: digest.clone(),
            binding_id: "rustup-reuse-test".into(),
            target_branch: "main".into(),
            target_sha: revision.clone(),
            participant_work_items: vec!["WI-TEST".into()],
            participant_heads: vec![revision],
            contract_digests: vec![digest.clone()],
            verifier: RuntimeCapabilityBinding {
                schema_version: 1,
                runtime_version: "1.0.1".into(),
                runtime_digest: digest,
                capability: "composition-test".into(),
            },
        },
        identity: CompositionIdentity::default(),
        commands: vec![command.clone()],
        reusable_node_ids: vec![command.node_id.clone()],
        preconditions: Vec::new(),
        timeout_seconds: 300,
    };
    let executable = resolve_executable(&worktree, "true", &environment)
        .expect("resolve the deterministic system utility");
    let identity_for = || {
        let runtime_toolchain_digest = observe_runtime_toolchain_digest(&worktree, &environment)?;
        observed_node_identity(
            &worktree,
            &input,
            &command,
            &[],
            &executable,
            &environment,
            Some(&runtime_toolchain_digest),
        )
    };

    let baseline = identity_for().expect("initial node identity");
    assert_eq!(identity_for(), Some(baseline.clone()));

    fs::write(
        rustup_home.join("settings.toml"),
        format!("# byte-only change\n{settings}"),
    )
    .expect("change settings bytes without changing their meaning");
    assert_ne!(identity_for(), Some(baseline.clone()));

    fs::write(rustup_home.join("settings.toml"), &settings).expect("restore settings");
    let cargo_config = PathBuf::from(&environment["CARGO_HOME"]).join("config.toml");
    fs::write(&cargo_config, b"[build]\njobs = 1\n").expect("write Cargo config");
    assert_ne!(identity_for(), Some(baseline.clone()));

    fs::remove_file(&cargo_config).expect("remove Cargo config");
    fs::write(
        rustc_path(&rustup_home.join("toolchains/stable-x86_64-unknown-linux-gnu")),
        b"changed linux rustc",
    )
    .expect("change selected toolchain bytes");
    assert_ne!(identity_for(), Some(baseline.clone()));

    fs::create_dir_all(rustup_home.join("toolchains/stable-aarch64-apple-darwin/bin"))
        .expect("create alternate-host toolchain bin directory");
    fs::create_dir_all(rustup_home.join("toolchains/stable-aarch64-apple-darwin/lib/rustlib"))
        .expect("create alternate-host rustlib directory");
    fs::write(
        rustup_home.join("toolchains/stable-aarch64-apple-darwin/bin/rustc"),
        b"Apple rustc",
    )
    .expect("write alternate-host compiler");
    fs::write(
        rustup_home.join("toolchains/stable-aarch64-apple-darwin/lib/rustlib/components"),
        b"rustc\n",
    )
    .expect("write alternate-host components");
    fs::write(
        rustup_home.join("toolchains/stable-aarch64-apple-darwin/lib/rustlib/manifest-host"),
        b"manifest\n",
    )
    .expect("write alternate-host manifest");
    let changed_host_settings = runtime_settings("aarch64-apple-darwin", "stable");
    fs::write(rustup_home.join("settings.toml"), changed_host_settings)
        .expect("change default host tuple");
    assert_ne!(identity_for(), Some(baseline));
}
