#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Hint {
    pub(crate) check: u8,
    pub(crate) last_phase: &'static str,
    pub(crate) cargo_ms: u32,
    pub(crate) exit: i32,
    pub(crate) first_site: Option<String>,
}

pub(crate) fn hints(stderr: &[u8], mut owner_exit: impl FnMut(u8) -> Option<i32>) -> Vec<Hint> {
    let mut seen: [Option<Hint>; 3] = [None, None, None];
    for row in stderr.split(|b| *b == b'\n') {
        let Some(raw) = row.strip_prefix(b"windows_stock_phase_summary_v1 ") else {
            continue;
        };
        if raw.len() > 64 {
            return Vec::new();
        }
        let Ok(value) = std::str::from_utf8(raw) else {
            return Vec::new();
        };
        let mut value = value.split_ascii_whitespace();
        let (Some(id), Some(stage), Some(ms), Some(code), site, None) = (
            value.next(),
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
            (0, "0") => "unobserved",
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
        if seen[slot].is_some()
            || cargo_ms > 9_999_999
            || site.is_some_and(|s| check != 0 || exit == 0 || !valid_site(s))
            || stage == "0" && site.is_none()
        {
            return Vec::new();
        }
        seen[slot] = Some(Hint {
            check,
            last_phase: phase,
            cargo_ms,
            exit,
            first_site: site.map(str::to_owned),
        });
    }
    seen.into_iter()
        .flatten()
        .filter(|hint| owner_exit(hint.check) == Some(hint.exit))
        .collect()
}

fn valid_site(value: &str) -> bool {
    let mut fields = value.split(':');
    let Some(code) = fields.next() else {
        return false;
    };
    let coordinates = match (fields.next(), fields.next(), fields.next()) {
        (None, None, None) => return code == "unknown" || known_code(code),
        (Some(line), Some(column), None) => (line, column),
        _ => return false,
    };
    known_code(code) && valid_coordinate(coordinates.0, 6) && valid_coordinate(coordinates.1, 5)
}

fn known_code(code: &str) -> bool {
    matches!(code, "link" | "clippy_eq_op")
        || code
            .strip_prefix('E')
            .is_some_and(|n| n.len() == 4 && n.bytes().all(|b| b.is_ascii_digit()))
}

fn valid_coordinate(value: &str, max: usize) -> bool {
    !value.starts_with('0')
        && !value.is_empty()
        && value.len() <= max
        && value.bytes().all(|b| b.is_ascii_digit())
}

pub(crate) fn fixture_hints(
    stderr: &[u8],
    authenticated_exit: Option<i32>,
) -> Vec<(u8, u8, u32, String)> {
    let Some(101) = authenticated_exit else {
        return Vec::new();
    };
    let mut seen: [Option<(u8, u8, u32, String)>; 55] = std::array::from_fn(|_| None);
    for row in stderr.split(|b| *b == b'\n') {
        let Some(row) = row.strip_prefix(b"windows_stock_fixture_summary_v1 11 ") else {
            continue;
        };
        let Ok(row) = std::str::from_utf8(row) else {
            return Vec::new();
        };
        let mut fields = row.split_ascii_whitespace();
        let (
            Some(case),
            Some(step),
            Some(ms),
            Some(last),
            Some(site),
            Some(fact),
            Some("101"),
            None,
        ) = (
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
        )
        else {
            return Vec::new();
        };
        let (Ok(case), Ok(step), Ok(ms)) =
            (case.parse::<u8>(), step.parse::<u8>(), ms.parse::<u32>())
        else {
            return Vec::new();
        };
        let Some(slot) = case
            .checked_sub(1)
            .and_then(|i| seen.get_mut(usize::from(i)))
        else {
            return Vec::new();
        };
        if slot.is_some() || !fixture_step(step) || ms > 9_999_999 {
            return Vec::new();
        }
        if (last != "-" && !last.parse::<u8>().is_ok_and(fixture_step))
            || !fixture_site(site)
            || !fixture_fact(case, fact)
        {
            return Vec::new();
        }
        *slot = Some((case, step, ms, format!("{last} {site} {fact}")));
    }
    seen.into_iter().flatten().collect()
}

fn fixture_step(value: u8) -> bool {
    matches!(value, 0..=4 | 13 | 15 | 25..=28 | 37..=46 | 60..=62 | 70..=91 | 110..=141 | 150..=177 | 179..=186 | 188..=202 | 204..=226 | 228..=234)
}

fn fixture_site(value: &str) -> bool {
    if value == "-" {
        return true;
    }
    let mut fields = value.split(':');
    let (Some(file), Some(line), Some(col), None) =
        (fields.next(), fields.next(), fields.next(), fields.next())
    else {
        return false;
    };
    file.parse::<u8>().is_ok_and(|n| (1..=6).contains(&n))
        && line.parse::<u32>().is_ok_and(|n| (1..=99_999).contains(&n))
        && col.parse::<u16>().is_ok_and(|n| (1..=1000).contains(&n))
}

fn fixture_fact(case: u8, value: &str) -> bool {
    if value == "-" {
        return true;
    }
    let Some((command, exit)) = value.split_once(':') else {
        return false;
    };
    let Some(id) = command.strip_prefix(if case <= 4 { 'g' } else { 'v' }) else {
        return false;
    };
    id.parse::<u8>()
        .is_ok_and(|n| n <= if case <= 4 { 11 } else { 2 })
        && (exit == "n" || exit.parse::<i32>().is_ok())
}
