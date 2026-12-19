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

fn fact(kind: char, id: u8, exit: Option<i32>) {
    if let Some((case, _)) = CASE.get() {
        let exit = exit.map_or_else(|| "n".to_owned(), |code| code.to_string());
        eprintln!("windows_library_fixture_fact_v2 {case} {kind}{id}:{exit}");
    }
}

pub(crate) fn git_kind(args: &[&str]) -> u8 {
    let skip = args
        .chunks_exact(2)
        .take_while(|pair| pair[0] == "-c")
        .count()
        * 2;
    match args.get(skip).copied() {
        Some("init") => 1,
        Some("config") => 2,
        Some("add") => 3,
        Some("commit") => 4,
        Some("clone") => 5,
        Some("rev-parse") => 6,
        Some("checkout") => 7,
        Some("status") => 8,
        Some("show") => 9,
        Some("diff") => 10,
        Some("log") => 11,
        _ => 0,
    }
}

pub(crate) fn git_begin(kind: u8) {
    fact('g', kind, None);
}

pub(crate) fn git_return(kind: u8, exit: Option<i32>) {
    fact('G', kind, exit);
}

pub(crate) fn verification_return(spawned: bool, timed_out: bool, exit: Option<i32>) {
    fact('v', if timed_out { 2 } else { u8::from(spawned) }, exit);
}
