use std::{cell::Cell, time::Instant};

thread_local! {
    static CASE: Cell<Option<(u8, Instant)>> = const { Cell::new(None) };
}

pub(crate) struct Scope {
    active: Option<(u8, Instant)>,
    step: u8,
}

fn emit((case, start): (u8, Instant), step: u8, edge: &str) {
    let ms = start.elapsed().as_millis().min(9_999_999);
    eprintln!("windows_library_fixture_v1 {case} {step} {edge} {ms}");
}

pub(crate) fn case(id: u8) -> Scope {
    let now = (id, Instant::now());
    CASE.set(Some(now));
    emit(now, 0, "in");
    Scope {
        active: Some(now),
        step: 0,
    }
}

pub(crate) fn step(step: u8) -> Scope {
    let active = CASE.get();
    if let Some(state) = active {
        emit(state, step, "in");
    }
    Scope { active, step }
}

impl Drop for Scope {
    fn drop(&mut self) {
        if let Some(state) = self.active {
            emit(
                state,
                self.step,
                if std::thread::panicking() {
                    "unwind"
                } else {
                    "out"
                },
            );
            if self.step == 0 {
                CASE.set(None);
            }
        }
    }
}
