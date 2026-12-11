pub(crate) const EVENT_METADATA_MODE: &str = "--native-event-metadata-regression";

pub(crate) const NATIVE_HOSTED_SESSION_SUPPORTED: bool = cfg!(any(target_os = "linux", windows));
pub(crate) const NATIVE_HOSTED_SESSION_UNAVAILABLE: &str = "native_hosted_gate_session_unavailable";

pub(crate) fn requires_native_hosted_session(command: &[String]) -> bool {
    let Some((cargo, harness)) = command
        .iter()
        .position(|arg| arg == "--")
        .map(|split| (&command[..split], &command[split + 1..]))
    else {
        return false;
    };
    if harness != [EVENT_METADATA_MODE] {
        return false;
    }
    let mut args = cargo.iter().map(String::as_str);
    if (args.next(), args.next()) != (Some("cargo"), Some("test")) {
        return false;
    }
    let mut package = false;
    let mut target = false;
    while let Some(arg) = args.next() {
        match arg {
            "--locked" | "--offline" | "--quiet" => {}
            "-p" if !package && args.next() == Some("cockpit-cli") => package = true,
            "--test" if !target && args.next() == Some("governance_integrity_fixture_tool") => {
                target = true;
            }
            _ => return false,
        }
    }
    package && target
}

#[cfg(test)]
mod tests {
    #[test]
    fn host_constraint_follows_the_exact_fixture_mode() {
        let command = |package: &str, test: &str, mode: &str| {
            ["cargo", "test", "-p", package, "--test", test, "--", mode].map(str::to_owned)
        };
        assert!(super::requires_native_hosted_session(&command(
            "cockpit-cli",
            "governance_integrity_fixture_tool",
            super::EVENT_METADATA_MODE
        )));
        assert!(!super::requires_native_hosted_session(&command(
            "cockpit-cli",
            "governance_integrity_fixture_tool",
            "--native-lifecycle-regression"
        )));
        assert!(!super::requires_native_hosted_session(&command(
            "cockpit-cli",
            "another_wrapper",
            super::EVENT_METADATA_MODE
        )));
        let mut mixed = command(
            "cockpit-cli",
            "governance_integrity_fixture_tool",
            super::EVENT_METADATA_MODE,
        )
        .to_vec();
        mixed.splice(6..6, ["--test".into(), "another_wrapper".into()]);
        assert!(!super::requires_native_hosted_session(&mixed));
    }
}
