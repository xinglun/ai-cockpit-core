#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Hint {
    pub(crate) check: u8,
    pub(crate) last_phase: &'static str,
    pub(crate) cargo_ms: u32,
    pub(crate) exit: i32,
}

pub(crate) fn hints(stderr: &[u8], mut owner_exit: impl FnMut(u8) -> Option<i32>) -> Vec<Hint> {
    let mut seen: [Option<Hint>; 3] = [None, None, None];
    for row in stderr.split(|b| *b == b'\n') {
        let Some(raw) = row.strip_prefix(b"windows_stock_phase_summary_v1 ") else {
            continue;
        };
        if raw.len() > 32 {
            return Vec::new();
        }
        let Ok(value) = std::str::from_utf8(raw) else {
            return Vec::new();
        };
        let mut value = value.split_ascii_whitespace();
        let (Some(id), Some(stage), Some(ms), Some(code), None) = (
            value.next(),
            value.next(),
            value.next(),
            value.next(),
            value.next(),
        ) else {
            return Vec::new();
        };
        let (slot, check) = match id {
            "0" => (0, 0),
            "11" => (1, 11),
            "12" => (2, 12),
            _ => return Vec::new(),
        };
        let phase = match (check, stage) {
            (0, "1") => "dependency_activity",
            (0, "2") => "compile_activity",
            (0, "3") => "numbered_error_shape",
            (0, "4") => "link_error_shape",
            (11 | 12, "5") => "harness_announced_shape",
            (11 | 12, "6") => "harness_running_shape",
            _ => return Vec::new(),
        };
        let (Ok(cargo_ms), Ok(exit)) = (ms.parse::<u32>(), code.parse::<i32>()) else {
            return Vec::new();
        };
        if seen[slot].is_some() || cargo_ms > 9_999_999 {
            return Vec::new();
        }
        seen[slot] = Some(Hint {
            check,
            last_phase: phase,
            cargo_ms,
            exit,
        });
    }
    seen.into_iter()
        .flatten()
        .filter(|hint| owner_exit(hint.check) == Some(hint.exit))
        .collect()
}
