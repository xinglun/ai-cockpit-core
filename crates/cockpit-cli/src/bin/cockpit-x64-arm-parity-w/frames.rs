const MAX_CASES: usize = 4096;
const MAX_ROSTER_CASE_BYTES: usize = 512;

pub(super) fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_ROSTER_CASE_BYTES
        && name.split("::").all(|segment| {
            !segment.is_empty()
                && segment
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        })
}

pub(super) fn roster(bytes: &[u8]) -> Result<Vec<&str>, &'static str> {
    let report = std::str::from_utf8(bytes).map_err(|_| "invalid_framing")?;
    if report.is_empty() {
        return Err("empty");
    }
    if !report.ends_with('\n') || report.contains('\r') {
        return Err("invalid_framing");
    }
    let mut cases = Vec::new();
    for line in report.lines() {
        let name = line.strip_suffix(": test").ok_or("unsupported_row")?;
        if !valid_name(name) {
            return Err("invalid_name");
        }
        if cases.last().is_some_and(|previous| *previous >= name) {
            return Err("duplicate_or_unsorted");
        }
        if cases.len() == MAX_CASES {
            return Err("over_limit");
        }
        cases.push(name);
    }
    if cases.is_empty() {
        Err("empty")
    } else {
        Ok(cases)
    }
}
