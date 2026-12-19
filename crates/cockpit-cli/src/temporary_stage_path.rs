use std::{
    io::{self, Write},
    sync::OnceLock,
    time::Instant,
};

fn time_zero() -> Option<Instant> {
    static START: OnceLock<Option<Instant>> = OnceLock::new();
    *START.get_or_init(|| {
        (std::env::var("COCKPIT_WINDOWS_NUMBERED_DIAGNOSTIC").as_deref() == Ok("v1")
            && std::env::var("CI_FAILURE_DIAGNOSTIC_SCOPE").as_deref() == Ok("windows-boundaries")
            && std::env::var("CARGO_NET_OFFLINE").as_deref() == Ok("true"))
        .then(Instant::now)
    })
}

fn send(stage: u8, edge: &str, state: &str, rc: Option<i32>) {
    if let Some(start) = time_zero() {
        let ms = start.elapsed().as_millis().min(9_999_999);
        let exit = rc.map_or_else(|| "none".to_owned(), |code| code.to_string());
        let _ = writeln!(
            io::stderr().lock(),
            "windows_numbered_path_v1 stage={stage} edge={edge} ms={ms} state={state} rc={exit}"
        );
    }
}

pub(super) fn enter(stage: u8) {
    send(stage, "in", "entered", None);
}

pub(super) fn returned(stage: u8, ok: bool, rc: Option<i32>) {
    send(stage, "out", if ok { "returned" } else { "error" }, rc);
}
