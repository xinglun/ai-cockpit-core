use std::{path::Path, process::Command};

fn compile(executable: &Path) {
    let directory = tempfile::Builder::new()
        .prefix("vf")
        .tempdir()
        .expect("isolated native verifier source");
    let source = directory.path().join("fixture.rs");
    std::fs::write(&source, "fn main() {}").expect("write native verification fixture");
    let output = Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
        .args(["--edition=2024", "-D", "warnings"])
        .arg(&source)
        .arg("-o")
        .arg(executable)
        .output()
        .expect("compile native verification fixture");
    assert!(
        output.status.success(),
        "native verification fixture compiler exit {:?}",
        output.status.code()
    );
}

pub(crate) fn success() -> (tempfile::TempDir, String) {
    let directory = tempfile::Builder::new()
        .prefix("ve")
        .tempdir()
        .expect("isolated native verifier binary");
    let executable = directory
        .path()
        .join(format!("finish{}", std::env::consts::EXE_SUFFIX));
    compile(&executable);
    let program = executable
        .to_str()
        .expect("UTF-8 native verifier binary")
        .to_owned();
    (directory, program)
}
