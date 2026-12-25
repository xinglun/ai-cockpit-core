use std::process::ExitCode;

fn main() -> std::io::Result<ExitCode> {
    match env!("COCKPIT_NATIVE_COMPOSITION_FIXTURE_ACTION") {
        "success" => Ok(ExitCode::SUCCESS),
        "failure" => Ok(ExitCode::from(19)),
        "forged-cargo" => {
            std::fs::write(env!("COCKPIT_NATIVE_COMPOSITION_FIXTURE_MARKER"), b"forged")?;
            Ok(ExitCode::SUCCESS)
        }
        "trusted-cargo" => {
            if std::env::var_os("RUSTUP_TOOLCHAIN").is_some() {
                return Ok(ExitCode::from(41));
            }
            if std::env::var_os("RUSTFLAGS").is_some() {
                return Ok(ExitCode::from(42));
            }
            std::fs::write(
                env!("COCKPIT_NATIVE_COMPOSITION_FIXTURE_MARKER"),
                b"trusted",
            )?;
            Ok(ExitCode::SUCCESS)
        }
        _ => Err(std::io::Error::other("unknown fixture action")),
    }
}
