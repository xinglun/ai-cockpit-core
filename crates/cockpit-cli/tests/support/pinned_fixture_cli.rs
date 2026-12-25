use std::{path::Path, time::Duration};

#[path = "isolated_executable_copy.rs"]
pub(crate) mod isolated_executable_copy;

pub(super) fn pin_fixture_cli(root: &Path) -> String {
    let runtime = root.join(format!("ai-cockpit{}", std::env::consts::EXE_SUFFIX));
    isolated_executable_copy::copy(
        Path::new(env!("CARGO_BIN_EXE_ai-cockpit")),
        &runtime,
        Duration::from_secs(120),
    )
    .expect("pin the fixture CLI bytes");
    runtime
        .into_os_string()
        .into_string()
        .expect("fixture CLI path")
}
