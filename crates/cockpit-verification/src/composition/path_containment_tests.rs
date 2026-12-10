use super::{
    CompositionCommand, controlled_command_environment, path_is_within, resolve_executable,
    trusted_executable_directories,
};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

#[test]
fn trusted_windows_path_prefix_ignores_case_but_respects_component_boundaries() {
    assert!(path_is_within(
        Path::new(r"C:\Windows\System32"),
        Path::new(r"c:\windows\system32\cmd.exe")
    ));
    assert!(!path_is_within(
        Path::new(r"C:\Windows\System32"),
        Path::new(r"C:\Windows\System32-evil\cmd.exe")
    ));
}

#[test]
fn controlled_composition_environment_can_resolve_windows_powershell() {
    let system_root = std::env::var_os("SystemRoot").expect("Windows SystemRoot");
    let powershell_dir =
        fs::canonicalize(Path::new(&system_root).join(r"System32\WindowsPowerShell\v1.0"))
            .expect("Windows PowerShell installation directory");
    let command = CompositionCommand {
        node_id: "powershell".into(),
        program: "powershell.exe".into(),
        args: Vec::new(),
        depends_on: Vec::new(),
        environment: BTreeMap::new(),
        input_paths: Vec::new(),
        covered_scenarios: Vec::new(),
        covered_constraints: Vec::new(),
    };
    let environment =
        controlled_command_environment(&command).expect("controlled composition environment");

    assert!(
        trusted_executable_directories().contains(&powershell_dir),
        "PowerShell is explicitly trusted without inheriting ambient PATH"
    );
    assert!(
        resolve_executable(&std::env::temp_dir(), &command.program, &environment).is_some(),
        "Windows composition fixtures can resolve their explicit PowerShell command"
    );
}
