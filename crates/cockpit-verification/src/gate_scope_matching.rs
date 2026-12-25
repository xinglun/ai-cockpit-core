use std::collections::BTreeSet;

pub(crate) fn normalize_gate_paths(paths: &[String]) -> Result<Vec<String>, String> {
    let mut normalized = BTreeSet::new();
    for raw in paths {
        let value = raw.replace('\\', "/");
        if value.is_empty() || value.starts_with('/') || value.starts_with("./") {
            return Err(raw.clone());
        }
        let mut parts = Vec::new();
        for part in value.split('/') {
            match part {
                "" | "." => {}
                ".." => return Err(raw.clone()),
                part => parts.push(part),
            }
        }
        if parts.is_empty() {
            return Err(raw.clone());
        }
        normalized.insert(parts.join("/"));
    }
    Ok(normalized.into_iter().collect())
}

pub(crate) fn wildcard_match(pattern: &str, value: &str) -> bool {
    wildcard_match_units(
        pattern.as_bytes(),
        value.as_bytes(),
        |&token| token == b'*',
        |&token, &byte| token == b'?' || token == byte,
    )
}

pub(crate) fn wildcard_match_units<P, V>(
    pattern: &[P],
    value: &[V],
    is_star: impl Fn(&P) -> bool,
    matches_one: impl Fn(&P, &V) -> bool,
) -> bool {
    let mut table = vec![vec![false; value.len() + 1]; pattern.len() + 1];
    table[0][0] = true;
    for index in 1..=pattern.len() {
        if is_star(&pattern[index - 1]) {
            table[index][0] = table[index - 1][0];
        }
    }
    for pattern_index in 1..=pattern.len() {
        for value_index in 1..=value.len() {
            let token = &pattern[pattern_index - 1];
            table[pattern_index][value_index] = if is_star(token) {
                table[pattern_index - 1][value_index] || table[pattern_index][value_index - 1]
            } else {
                matches_one(token, &value[value_index - 1])
                    && table[pattern_index - 1][value_index - 1]
            };
        }
    }
    table[pattern.len()][value.len()]
}
