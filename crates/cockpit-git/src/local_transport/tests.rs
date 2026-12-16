use super::{LocalGitTransport, ObservationTransport};
use std::{fs, process::Command};

#[test]
fn exact_local_operand_keeps_identity_and_constrains_transport_to_file() {
    let directory = tempfile::tempdir().unwrap();
    let bare = directory.path().join("bare space #%.git");
    let output = Command::new("git")
        .current_dir(directory.path())
        .args(["init", "-q", "--bare", "bare space #%.git"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let canonical = bare.canonicalize().unwrap();
    let bound = canonical.to_str().unwrap();
    let local = LocalGitTransport::from_exact_target(bound).unwrap();
    assert_eq!(
        std::path::Path::new(local.operand())
            .canonicalize()
            .unwrap(),
        canonical
    );
    let selected = ObservationTransport::from_bound_target(bound, false).unwrap();
    assert!(matches!(&selected, ObservationTransport::Local(_)));
    let mut command = Command::new("git");
    selected.constrain_local(&mut command);
    let advertised = command
        .current_dir(directory.path())
        .args(["ls-remote", "--refs", "--", selected.operand()])
        .output()
        .unwrap();
    assert!(advertised.status.success(), "{advertised:?}");
    assert!(advertised.stdout.is_empty());
    assert!(LocalGitTransport::from_exact_target("bare space #%.git").is_none());
    fs::remove_dir_all(&bare).unwrap();
    assert!(LocalGitTransport::from_exact_target(bound).is_none());
    #[cfg(not(windows))]
    assert!(matches!(
        ObservationTransport::from_bound_target(bound, false),
        Some(ObservationTransport::Local(_))
    ));
}

#[test]
fn nonlocal_observation_keeps_the_existing_protocol_route_and_literal() {
    for bound in [
        "https://example.invalid/owner/repo",
        "git@example.invalid:owner/repo",
        "ssh://git@example.invalid/owner/repo",
        "file:///existing/repo",
        "../receiver",
    ] {
        assert!(LocalGitTransport::from_exact_target(bound).is_none());
        let selected = ObservationTransport::from_bound_target(bound, false).unwrap();
        assert!(matches!(selected, ObservationTransport::Unchanged(raw) if raw == bound));
        let mut command = Command::new("git");
        selected.constrain_local(&mut command);
        assert_eq!(command.get_envs().count(), 0);
    }
}

#[cfg(windows)]
#[test]
fn exact_windows_drive_rendering_never_interprets_an_unsupported_namespace_as_ssh() {
    assert_eq!(
        super::native_operand(r"\\?\C:\foo #%.git").as_deref(),
        Some("C:/foo #%.git")
    );
    for bound in [
        r"\\?\UNC\server\share\bare.git",
        r"\\server\share\bare.git",
        r"\\?\GLOBALROOT\Device\HarddiskVolume1\bare.git",
        r"\\.\NUL",
    ] {
        assert!(super::native_operand(bound).is_none(), "{bound}");
        assert!(
            ObservationTransport::from_bound_target(bound, false).is_none(),
            "{bound}"
        );
    }
}
