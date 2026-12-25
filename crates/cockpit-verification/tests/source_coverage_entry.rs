use std::{fs, path::Path, process::Command};

#[test]
fn source_coverage_is_an_opt_in_cargo_alias() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    assert_exact_coverage_alias(Command::new(env!("CARGO")).current_dir(root));
}

#[test]
fn source_coverage_alias_is_not_duplicated_in_a_nested_release_checkout() {
    let fixture = tempfile::tempdir().expect("create nested source fixture");
    let outer = fixture.path().join("checkout");
    let inner = outer.join("release-source");
    let cargo_home = fixture.path().join("cargo-home");
    let config = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.cargo/config.toml");
    fs::create_dir(&cargo_home).expect("create isolated Cargo home");
    for root in [&outer, &inner] {
        let directory = root.join(".cargo");
        fs::create_dir_all(&directory).expect("create checkout Cargo config directory");
        fs::copy(&config, directory.join("config.toml")).expect("copy repository Cargo config");
    }
    assert_exact_coverage_alias(
        Command::new(env!("CARGO"))
            .current_dir(inner)
            .env("CARGO_HOME", cargo_home)
            .env_remove("CARGO_ALIAS_COVERAGE"),
    );
}

fn assert_exact_coverage_alias(command: &mut Command) {
    let output = command
        .args(["--color", "never", "--list"])
        .output()
        .expect("list Cargo commands at the Core source root");
    assert!(output.status.success(), "{:?}", output.stderr);
    let commands = String::from_utf8(output.stdout).expect("Cargo command list");
    let alias = commands
        .lines()
        .find(|line| line.split_ascii_whitespace().next() == Some("coverage"))
        .expect("the source tree must expose the opt-in coverage entry point");
    assert!(
        alias.split_once("alias:").is_some_and(|(_, command)| {
            command
                .split_ascii_whitespace()
                .eq(["llvm-cov", "--locked", "--no-cfg-coverage"])
        }),
        "the opt-in alias must not set a policy threshold or alter test behavior: {alias}"
    );
}
