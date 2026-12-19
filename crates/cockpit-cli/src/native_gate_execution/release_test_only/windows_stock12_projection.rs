use std::collections::{BTreeMap, BTreeSet};
use std::{fs::OpenOptions, io::Read, path::Path};

const SIDE_CAP: usize = 8192;
const CASE_CAP: usize = 16;

fn regular_read(path: &Path, cap: usize) -> Option<Vec<u8>> {
    let mut open = OpenOptions::new();
    open.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        open.custom_flags(0x0020_0000);
    }
    let file = open.open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.file_type().is_symlink() || meta.len() > cap as u64 {
        return None;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return None;
        }
    }
    let mut out = Vec::new();
    file.take(cap as u64 + 1).read_to_end(&mut out).ok()?;
    (out.len() <= cap && out.len() as u64 == meta.len()).then_some(out)
}

fn owner(root: &Path, check: u8) -> Option<String> {
    let row = String::from_utf8(regular_read(
        &root.join(format!("windows-native-v1-check-{check}.enter")),
        256,
    )?)
    .ok()?;
    let fields = row.strip_suffix('\n')?.split(' ').collect::<Vec<_>>();
    let ["v1", head, tree, id, ms, "enter", "none"] = fields.as_slice() else {
        return None;
    };
    let hex = |s: &str| {
        s.len() == 40
            && s.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    };
    (matches!(check, 11 | 12)
        && *id == format!("check-{check}")
        && hex(head)
        && hex(tree)
        && ms.parse::<u64>().is_ok())
    .then_some(row)
}

pub(super) fn project(
    root: &Path,
    head: &str,
    tree: &str,
    owner_exit: Option<i32>,
    check: u8,
) -> Option<Vec<String>> {
    let stamp = owner(root, check)?;
    if !stamp.starts_with(&format!("v1 {head} {tree} check-{check} ")) {
        return None;
    }
    let bytes = regular_read(
        &root.join(format!("windows-stock-check-{check}-observation-v1")),
        SIDE_CAP,
    )?;
    let body = std::str::from_utf8(&bytes).ok()?.strip_prefix(&stamp)?;
    let body = body.strip_suffix('\n')?;
    let mut result = Vec::new();
    let mut enters = BTreeMap::new();
    let mut leaves = BTreeSet::new();
    let mut good = BTreeSet::new();
    let mut proof_seen = false;
    let mut cargo_exit = None;
    let mut fixtures = String::new();
    let mut roster = None;
    for row in body.lines() {
        if proof_seen {
            return None;
        }
        if check == 11 && row.starts_with("windows_stock_fixture_summary_v1 ") {
            if row.len() > 100 || fixtures.len() + row.len() + 1 > 6144 {
                return None;
            }
            fixtures.push_str(row);
            fixtures.push('\n');
            continue;
        }
        let parts = row.split(' ').collect::<Vec<_>>();
        match parts.as_slice() {
            [step, edge, state, ms, rc] => {
                let step = step.parse::<u8>().ok()?;
                let ms = ms.parse::<u64>().ok()?;
                if !(matches!(step, 52..=56 | 61..=66)) {
                    return None;
                }
                if *rc != "-" && (step != 55 || *edge != "out" || rc.parse::<i32>().is_err()) {
                    return None;
                }
                if step == 55 && *edge == "out" {
                    cargo_exit = rc.parse::<i32>().ok();
                }
                match (*edge, *state) {
                    ("in", "entered") if enters.insert(step, ms).is_none() => (),
                    ("out", "returned" | "error")
                        if enters.get(&step).is_some_and(|start| ms >= *start)
                            && leaves.insert(step) =>
                    {
                        if *state == "returned" {
                            good.insert(step);
                        }
                    }
                    _ => return None,
                }
                result.push(row.to_owned());
            }
            ["fixtures", exit, count] if check == 11 => {
                let count = decimal(count)?;
                if ![52, 53, 54, 56].iter().all(|id| good.contains(id))
                    || cargo_exit != owner_exit
                    || exit.parse::<i32>().ok() != owner_exit
                    || count != fixtures.lines().count()
                    || count > 55
                {
                    return None;
                }
                let hints =
                    super::bounded_phase_forward::fixture_hints(fixtures.as_bytes(), owner_exit);
                if hints.len() != count {
                    return None;
                }
                result.extend(
                    hints
                        .into_iter()
                        .map(|(case, step, ms, detail)| format!("fixture {case} {step} {ms} {detail}")),
                );
                result.push(row.to_owned());
                proof_seen = true;
            }
            ["roster", declared, consumed, index, pass, bad, skip, reason] if check == 12 => {
                if roster.is_some() || !enters.contains_key(&64) || leaves.contains(&64) {
                    return None;
                }
                let (declared, consumed, index, pass, bad, skip) = (
                    decimal(declared)?,
                    decimal(consumed)?,
                    decimal(index)?,
                    decimal(pass)?,
                    decimal(bad)?,
                    decimal(skip)?,
                );
                let complete = *reason == "complete";
                if !(1..=4096).contains(&declared)
                    || pass + bad + skip != consumed
                    || if complete {
                        consumed != declared || index != 0
                    } else {
                        index != consumed + 1
                            || index > declared
                            || !matches!(
                                *reason,
                                "missing"
                                    | "non_result"
                                    | "delimiter"
                                    | "name_cap"
                                    | "name_shape"
                                    | "duplicate"
                                    | "status"
                            )
                    }
                {
                    return None;
                }
                roster = Some((complete, pass, bad, skip));
                if [52, 53, 54, 56, 61, 62, 63]
                    .iter()
                    .all(|id| good.contains(id))
                    && cargo_exit.is_some()
                    && cargo_exit == owner_exit
                {
                    result.push(row.to_owned());
                }
            }
            ["proof", exit, pass, bad, skip, omitted, cases] if check == 12 => {
                if !(61..=66).all(|id| good.contains(&id))
                    || ![52, 53, 54, 56].iter().all(|id| good.contains(id))
                {
                    return None;
                }
                let (pass, bad, skip, omitted) = (
                    decimal(pass)?,
                    decimal(bad)?,
                    decimal(skip)?,
                    decimal(omitted)?,
                );
                let mut names = BTreeSet::new();
                if *cases != "-"
                    && cases
                        .split(',')
                        .any(|case| !case_name(case) || !names.insert(case))
                {
                    return None;
                }
                if roster != Some((true, pass, bad, skip))
                    || names.len() != bad.min(CASE_CAP)
                    || omitted != bad - names.len()
                    || pass + bad + skip == 0
                    || exit.parse::<i32>().ok() != cargo_exit
                    || cargo_exit != owner_exit
                    || owner_exit != Some(if bad == 0 { 0 } else { 101 })
                {
                    return None;
                }
                result.push(row.to_owned());
                proof_seen = true;
            }
            _ => return None,
        }
    }
    if let Some((complete, _, _, _)) = roster
        && leaves.contains(&64)
        && good.contains(&64) != complete
    {
        return None;
    }
    Some(result)
}

fn decimal(field: &str) -> Option<usize> {
    (!field.is_empty() && field.len() <= 6 && field.bytes().all(|b| b.is_ascii_digit()))
        .then(|| field.parse().ok())
        .flatten()
}

fn case_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 192
        && name.split("::").all(|part| {
            !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        })
}
