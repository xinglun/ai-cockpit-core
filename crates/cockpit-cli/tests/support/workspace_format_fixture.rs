use std::{fs, path::Path, process::Command};

pub fn write_package(checkout: &Path, version: &str) {
    fs::write(
        checkout.join("Cargo.toml"),
        format!(
            "[package]\nname = \"cockpit-cli\"\nversion.workspace = true\nedition = \"2021\"\n[[bin]]\nname = \"ai-cockpit\"\npath = \"src/main.rs\"\n[workspace]\n[workspace.package]\nversion = \"{version}\"\n"
        ),
    )
    .unwrap();
    fs::write(
        checkout.join("Cargo.lock"),
        format!("version = 4\n\n[[package]]\nname = \"cockpit-cli\"\nversion = \"{version}\"\n"),
    )
    .unwrap();
}

pub fn isolated_cli(target: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
    command.env("CARGO_TARGET_DIR", target);
    command
}

pub fn write_forwarder(checkout: &Path) {
    fs::write(
        checkout.join("formatter-path"),
        env!("CARGO_BIN_EXE_ai-cockpit"),
    )
    .unwrap();
    fs::write(
        checkout.join("src/main.rs"),
        r#"fn main() {
    let runtime = std::fs::canonicalize(include_str!("../formatter-path")).unwrap();
    let own = std::env::current_exe().unwrap().canonicalize().unwrap();
    assert_ne!(runtime, own, "formatter fixture cannot forward to itself");
    let status = std::process::Command::new(runtime)
        .args(std::env::args_os().skip(1))
        .status()
        .unwrap();
    std::process::exit(status.code().unwrap_or(1));
}
"#,
    )
    .unwrap();
}
