use std::io::Write;
use std::time::Instant;

pub(crate) fn step<T>(case: &str, phase: &str, run: impl FnOnce() -> T) -> T {
    let _scope = Scope::new(case, phase);
    run()
}

pub(crate) struct Scope<'a> {
    case: &'a str,
    phase: &'a str,
    start: Instant,
}

impl<'a> Scope<'a> {
    pub(crate) fn new(case: &'a str, phase: &'a str) -> Self {
        emit(case, phase, "in", 0);
        Self {
            case,
            phase,
            start: Instant::now(),
        }
    }
}

impl Drop for Scope<'_> {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            emit(
                self.case,
                self.phase,
                "out",
                self.start.elapsed().as_millis(),
            );
        }
    }
}

fn emit(case: &str, phase: &str, edge: &str, elapsed: u128) {
    let _ = writeln!(
        std::io::stderr().lock(),
        "COCKPIT_CASE_STEP:{case}:{phase}:{edge}:{elapsed}"
    );
}
