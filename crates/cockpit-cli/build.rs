fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu")
        && std::env::var("PROFILE").as_deref() == Ok("debug")
    {
        println!(
            "cargo::rustc-link-arg-bin=cockpit-process-observer-test-runner=-Wl,--strip-debug"
        );
    }
}
