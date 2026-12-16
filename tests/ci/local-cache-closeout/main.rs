#[cfg(target_os = "macos")]
mod darwin;

pub fn require_supported_host() -> std::io::Result<()> {
    if cfg!(target_os = "macos") {
        Ok(())
    } else {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "managed cache closeout is supported only on macOS",
        ))
    }
}

pub fn main() -> std::process::ExitCode {
    if let Err(error) = require_supported_host() {
        eprintln!("{error}");
        return std::process::ExitCode::from(2);
    }
    #[cfg(target_os = "macos")]
    {
        darwin::main()
    }
    #[cfg(not(target_os = "macos"))]
    std::process::ExitCode::from(2)
}

#[test]
fn local_cache_platform_admission_is_explicit() {
    assert_eq!(require_supported_host().is_ok(), cfg!(target_os = "macos"));
    #[cfg(not(target_os = "macos"))]
    assert_eq!(
        require_supported_host().unwrap_err().kind(),
        std::io::ErrorKind::Unsupported
    );
}
