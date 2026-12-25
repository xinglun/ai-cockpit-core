use std::path::Path;

const HISTORICAL_OMISSION_FAMILIES: &[&str] = &[
    "android-fixture-adaptation",
    "flutter-fixture-adaptation",
    "instruction-traceability",
    "ios-swift-fixture-adaptation",
    "mixed-monorepo-fixture-adaptation",
    "python-fixture-adaptation",
    "reference-file-comparison",
    "reference-parity",
    "typescript-fixture-adaptation",
];

pub(super) fn registered_historical_omission(path: &Path) -> bool {
    if path.parent() != Some(Path::new("docs/reference")) {
        return false;
    }
    let Some(stem) = path.file_stem().and_then(|name| name.to_str()) else {
        return false;
    };
    let family = stem
        .strip_suffix(".ja")
        .or_else(|| stem.strip_suffix(".zh-CN"))
        .unwrap_or(stem);
    path.extension().is_some_and(|extension| extension == "md")
        && HISTORICAL_OMISSION_FAMILIES.contains(&family)
}

const AUDIENCE_ROLES: &[&str] = &[
    "adopter",
    "agent",
    "auditor",
    "contributor",
    "maintainer",
    "reviewer",
    "security",
    "user",
];

pub(super) fn check_audience(head: &str) -> Result<(), &'static str> {
    let mut lines = head.lines().peekable();
    let mut seen_field = false;
    let mut roles = Vec::new();
    while let Some(line) = lines.next() {
        let Some(value) = line.strip_prefix("audience:") else {
            continue;
        };
        if seen_field {
            return Err("audience must appear exactly once");
        }
        seen_field = true;
        let value = value.trim();
        if value.is_empty() {
            while let Some(line) = lines.peek() {
                if !line.starts_with(char::is_whitespace) {
                    break;
                }
                let Some(role) = line.trim().strip_prefix("- ") else {
                    return Err("audience must be a list of reader roles");
                };
                roles.push(role.trim());
                lines.next();
            }
        } else if let Some(list) = value.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            roles.extend(list.split(',').map(str::trim));
        } else {
            return Err("audience must be a list of reader roles");
        }
    }
    if roles.is_empty() || roles.iter().any(|role| !AUDIENCE_ROLES.contains(role)) {
        return Err("audience must name only known reader roles");
    }
    roles.sort_unstable();
    if roles.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err("audience must not repeat a reader role");
    }
    Ok(())
}

pub(super) fn check_status<'a>(
    values: impl IntoIterator<Item = &'a str>,
) -> Result<(), &'static str> {
    let mut values = values.into_iter();
    if !matches!(values.next(), Some("draft" | "current" | "retired")) || values.next().is_some() {
        return Err(
            "status must be exactly one documentation lifecycle value: draft, current, or retired",
        );
    }
    Ok(())
}
