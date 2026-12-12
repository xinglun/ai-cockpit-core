use std::process::Command;

#[test]
fn source_coverage_is_an_opt_in_cargo_alias() {
    let output = Command::new(env!("CARGO"))
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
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
