use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, path::Path};
use syn::visit::Visit;

pub(super) const INVENTORY: &str = "tests/ci/configuration-reference-inventory.json";
const GUARD: &str = "crates/cockpit-verification/src/bin/projection_boundary/configuration_ssot.rs";

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Reference {
    pub path: String,
    pub family: String,
    pub occurrences: usize,
    pub sha256: String,
}

fn token(line: &str, prefix: &str) -> bool {
    line.split(|ch: char| !(ch.is_ascii_alphanumeric() || matches!(ch, '-' | '.')))
        .any(|part| {
            part.strip_prefix(prefix).is_some_and(|tail| {
                tail.starts_with(|ch: char| ch.is_ascii_digit()) || tail == "latest"
            })
        })
}

fn full_oid(oid: &str) -> bool {
    cockpit_core::lower_hex::has_width(oid, &[40, 64])
        && oid.bytes().any(|byte| matches!(byte, b'a'..=b'f'))
}

fn prospective_object_matches(requirement: &str, paths: &[String]) -> usize {
    let header = requirement
        .strip_prefix("Prospective ")
        .and_then(|text| text.split_once(". "))
        .and_then(|(sentence, _)| sentence.split_once(" plan on "))
        .and_then(|(_, objects)| objects.split_once(", tree "))
        .filter(|(commit, tree)| full_oid(commit) && full_oid(tree))
        .map_or(0, |(commit, tree)| {
            commit.matches("900").count() + tree.matches("900").count()
        });
    let preimages = (|| {
        let (_, listing) = requirement.rsplit_once(". Exact preimages: ")?;
        let mut records = listing.strip_suffix('.')?.split(", ");
        let mut count = 0;
        for path in paths {
            let (name, oid) = records.next()?.rsplit_once(' ')?;
            if name != path || !full_oid(oid) {
                return None;
            }
            count += oid.matches("900").count();
        }
        records.next().is_none().then_some(count)
    })();
    header + preimages.unwrap_or(0)
}

fn original_source_matches(requirement: &str, paths: &[String]) -> Option<usize> {
    let marker = "\nOriginal sources:\n";
    if requirement.matches(marker).count() != 1 {
        return None;
    }
    let (_, listing) = requirement.split_once(marker)?;
    let mut records = listing.split('\n');
    let mut seen = std::collections::BTreeSet::new();
    let mut matches = 0;
    for path in paths {
        let (oid, name) = records
            .next()?
            .strip_prefix("100644 blob ")?
            .split_once('\t')?;
        if name != path
            || !seen.insert(name)
            || name.split('/').any(|part| matches!(part, "" | "." | ".."))
            || name.contains(['\\', '"'])
            || name.chars().any(char::is_control)
            || !full_oid(oid)
        {
            return None;
        }
        matches += oid.matches("900").count();
    }
    records.next().is_none().then_some(matches)
}

fn checksum_reference_matches(prose: &str) -> usize {
    let mut tokens = prose
        .split(|ch: char| {
            ch.is_ascii_whitespace()
                || matches!(
                    ch,
                    ':' | '=' | ',' | ';' | '.' | '`' | '(' | ')' | '[' | ']'
                )
        })
        .filter(|token| !token.is_empty())
        .peekable();
    let mut matches = 0;
    while let Some(token) = tokens.next() {
        if (token.eq_ignore_ascii_case("sha-256") || token.eq_ignore_ascii_case("sha256"))
            && let Some(digest) = tokens.peek()
            && digest.len() == 64
            && full_oid(digest)
        {
            matches += digest.matches("900").count();
            let _ = tokens.next();
        }
    }
    matches
}

fn source_object_matches(relative: &str, source: &str) -> Option<(usize, usize)> {
    let id = relative
        .strip_prefix("tests/ci/guardrail/decisions/")?
        .strip_suffix(".json")?;
    if id.is_empty() || id.contains('/') || !source.contains("900") {
        return None;
    }
    let decision: cockpit_verification::guardrail::Decision = serde_json::from_str(source).ok()?;
    if decision.id != id || decision.paths.is_empty() {
        return None;
    }
    let requirement = &decision.requirement;
    let (prose, objects) = if let Some((prose, _)) = requirement.split_once("\nOriginal sources:\n")
    {
        (
            prose,
            original_source_matches(requirement, &decision.paths)?,
        )
    } else {
        let prose = requirement
            .rsplit_once(". Exact preimages: ")
            .map_or(requirement.as_str(), |(prose, _)| prose);
        (
            prose,
            prospective_object_matches(requirement, &decision.paths),
        )
    };
    let matches = objects + checksum_reference_matches(prose);
    if matches == 0 || source.matches("\"requirement\"").count() != 1 {
        return None;
    }
    let value = serde_json::to_string(&decision.requirement).ok()?;
    let field = format!("\"requirement\": {value}");
    let line = source
        .lines()
        .position(|line| line.trim().trim_end_matches(',') == field)?;
    Some((line, matches))
}

fn selected(line: &str, source_matches: usize) -> Vec<&'static str> {
    let mut families = Vec::new();
    if ["macos-", "ubuntu-", "windows-"]
        .iter()
        .any(|prefix| token(line, prefix))
    {
        families.push("runner configuration");
    }
    if [
        "aarch64-apple-darwin",
        "x86_64-apple-darwin",
        "x86_64-unknown-linux-gnu",
        "aarch64-unknown-linux-gnu",
        "x86_64-pc-windows-msvc",
    ]
    .iter()
    .any(|value| line.contains(value))
    {
        families.push("platform target");
    }
    if line.contains("toolchain:")
        || line.contains("rust-version")
        || line.contains("RUSTUP_TOOLCHAIN")
        || line.starts_with("channel = ")
        || line.contains("1.100.1")
    {
        families.push("toolchain");
    }
    if line.contains("uses:")
        || [
            "actions/checkout@",
            "actions/upload-artifact@",
            "actions/download-artifact@",
            "actions/attest-build-provenance@",
            "anchore/sbom-action@",
            "softprops/action-gh-release@",
            "dtolnay/rust-toolchain@",
        ]
        .iter()
        .any(|value| line.contains(value))
    {
        families.push("action pin");
    }
    if line.contains("timeout-minutes")
        || (line.matches("900").count() > source_matches && {
            let lower = line.to_ascii_lowercase();
            ["timeout", "budget", "deadline", "duration"]
                .iter()
                .any(|value| lower.contains(value))
        })
    {
        families.push("time budget");
    }
    if [
        "WORKSPACE_TEST_WORKERS",
        "WORKSPACE_TEST_THREADS",
        "CARGO_INCREMENTAL",
    ]
    .iter()
    .any(|value| line.contains(value))
    {
        families.push("execution resources");
    }
    if [
        "core.autocrlf",
        "RUNNER_TEMP",
        "TMPDIR",
        "GIT_CONFIG_COUNT",
        "GIT_CONFIG_NOSYSTEM",
        "GIT_CONFIG_GLOBAL",
        "GIT_ALLOW_PROTOCOL",
        "GIT_TERMINAL_PROMPT",
        "GIT_NO_LAZY_FETCH",
        "GIT_OPTIONAL_LOCKS",
        "core.fsmonitor",
        "GIT_CONFIG_KEY_0",
        "GIT_CONFIG_VALUE_0",
    ]
    .iter()
    .any(|value| line.contains(value))
    {
        families.push("Git and temporary environment");
    }
    if [
        "release-native-",
        "helper_artifact",
        "runnerImage",
        "runner_image",
        "helper_binary",
        "cockpit-release-tool-",
    ]
    .iter()
    .any(|value| line.contains(value))
    {
        families.push("artifact and evidence binding");
    }
    families
}

fn runner_literal(text: &str) -> bool {
    ["macos-", "ubuntu-", "windows-"]
        .iter()
        .any(|prefix| token(text, prefix))
}

struct RunnerDeclarations {
    found: Option<String>,
    pin_owner: bool,
}

fn competing_literal(text: &str) -> bool {
    if runner_literal(text) {
        return true;
    }
    let known = [
        "actions/checkout",
        "actions/upload-artifact",
        "actions/download-artifact",
        "actions/attest-build-provenance",
        "anchore/sbom-action",
        "softprops/action-gh-release",
        "dtolnay/rust-toolchain",
    ];
    known.iter().any(|action| {
        cockpit_verification::action_runtime_policy::approved_action_reference(action).is_some_and(
            |reference| {
                let sha = reference.split_once('@').expect("registered pin").1;
                text.contains(&reference) || text == sha
            },
        )
    }) || text == cockpit_verification::workflow_structure::workflow_profile::rust_channel()
}

fn test_only(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path().is_ident("test")
            || (attr.path().is_ident("cfg")
                && attr
                    .parse_args::<syn::Ident>()
                    .is_ok_and(|name| name == "test"))
    })
}

impl<'ast> Visit<'ast> for RunnerDeclarations {
    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if let syn::Expr::Path(path) = call.func.as_ref() {
            let names = path
                .path
                .segments
                .iter()
                .map(|segment| segment.ident.to_string())
                .collect::<Vec<_>>();
            if names == ["Check", "Forbid"]
                && call.args.len() == 2
                && let Some(syn::Expr::Call(pattern)) = call.args.first()
                && let syn::Expr::Path(path) = pattern.func.as_ref()
            {
                let names = path
                    .path
                    .segments
                    .iter()
                    .map(|segment| segment.ident.to_string())
                    .collect::<Vec<_>>();
                let retired = |expression: &syn::Expr| matches!(expression, syn::Expr::Lit(literal) if matches!(&literal.lit, syn::Lit::Str(text) if ["ubuntu-latest", "windows-latest", "macos-13", "macos-14"].contains(&text.value().as_str())));
                let explicit_negative = if names == ["LinePattern", "Contains"] {
                    pattern.args.len() == 1 && pattern.args.first().is_some_and(retired)
                } else if names == ["LinePattern", "Any"] {
                    matches!(pattern.args.first(), Some(syn::Expr::Reference(reference)) if matches!(reference.expr.as_ref(), syn::Expr::Array(array) if array.elems.iter().all(retired)))
                } else {
                    false
                };
                if explicit_negative {
                    self.visit_expr(&call.args[1]);
                    return;
                }
            }
        }
        syn::visit::visit_expr_call(self, call);
    }
    fn visit_item_const(&mut self, item: &'ast syn::ItemConst) {
        if !(self.pin_owner && item.ident == "ACTIONS") {
            syn::visit::visit_item_const(self, item);
        }
    }
    fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
        if !test_only(&item.attrs) {
            syn::visit::visit_item_mod(self, item);
        }
    }
    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        if !test_only(&item.attrs) {
            syn::visit::visit_item_fn(self, item);
        }
    }
    fn visit_lit_str(&mut self, lit: &'ast syn::LitStr) {
        if competing_literal(&lit.value()) {
            self.found = Some(lit.value());
        }
    }
    fn visit_macro(&mut self, item: &'ast syn::Macro) {
        fn inspect(tokens: proc_macro2::TokenStream, found: &mut Option<String>) {
            for token in tokens {
                match token {
                    proc_macro2::TokenTree::Group(group) => inspect(group.stream(), found),
                    proc_macro2::TokenTree::Literal(literal) => {
                        if let Ok(text) = syn::parse2::<syn::LitStr>(
                            proc_macro2::TokenTree::Literal(literal).into(),
                        ) && competing_literal(&text.value())
                        {
                            *found = Some(text.value());
                        }
                    }
                    _ => {}
                }
            }
        }
        inspect(item.tokens.clone(), &mut self.found);
    }
}

fn reject_competing_runner(root: &Path, path: &str) -> Result<(), String> {
    if !path.ends_with(".rs") || (path.starts_with("crates/") && path.contains("/tests/")) {
        return Ok(());
    }
    let source = super::read(root, path)?;
    let file = syn::parse_file(&source).map_err(|e| format!("{path}: {e}"))?;
    let mut visitor = RunnerDeclarations {
        found: None,
        pin_owner: path == "crates/cockpit-verification/src/action_runtime_policy.rs",
    };
    visitor.visit_file(&file);
    if let Some(literal) = visitor.found {
        return Err(format!(
            "{path}: competing runner configuration literal {literal:?}; use the registered profile"
        ));
    }
    Ok(())
}

fn collect(root: &Path, dir: &Path, output: &mut Vec<Reference>) -> Result<(), String> {
    for entry in fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        let relative = path
            .strip_prefix(root)
            .map_err(|e| e.to_string())?
            .components()
            .map(|part| part.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        if entry.file_name() == ".git"
            || entry.file_name() == "target"
            || entry.file_name() == "node_modules"
        {
            continue;
        }
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        if kind.is_dir() {
            if path.join(".git").symlink_metadata().is_ok() {
                continue;
            }
            collect(root, &path, output)?;
            continue;
        }
        if relative == INVENTORY
            || relative == GUARD
            || !matches!(
                path.extension().and_then(|part| part.to_str()),
                Some("rs" | "yml" | "yaml" | "toml" | "json" | "sh" | "ps1" | "py")
            )
        {
            continue;
        }
        if !kind.is_file() {
            return Err(format!(
                "{relative}: configuration source is not a regular file"
            ));
        }
        let exact_budget_owner = matches!(
            relative.as_str(),
            "crates/cockpit-protocol/src/verification_timeout_rule.rs"
                | "tests/ci/hci_formal_budget.rs"
        );
        let source = fs::read_to_string(&path).map_err(|e| format!("{relative}: {e}"))?;
        let mut lines = BTreeMap::<&str, Vec<&str>>::new();
        let metadata = source_object_matches(&relative, &source);
        for (index, line) in source.lines().map(str::trim).enumerate() {
            let source_matches = metadata
                .filter(|(row, _)| *row == index)
                .map_or(0, |(_, count)| count);
            let mut families = selected(line, source_matches);
            if exact_budget_owner && !line.is_empty() && !families.contains(&"time budget") {
                families.push("time budget");
            }
            for family in families {
                lines.entry(family).or_default().push(line);
            }
        }
        for (family, mut matches) in lines {
            matches.sort_unstable();
            let mut hasher = Sha256::new();
            for line in &matches {
                hasher.update(line.as_bytes());
                hasher.update(b"\n");
            }
            output.push(Reference {
                path: relative.clone(),
                family: family.into(),
                occurrences: matches.len(),
                sha256: format!("{:x}", hasher.finalize()),
            });
        }
    }
    Ok(())
}

pub(super) fn snapshot(root: &Path) -> Result<Vec<Reference>, String> {
    let mut observed = Vec::new();
    collect(root, root, &mut observed)?;
    observed.sort_by(|left, right| (&left.path, &left.family).cmp(&(&right.path, &right.family)));
    Ok(observed)
}

pub(super) fn validate(root: &Path) -> Result<(), String> {
    validate_except(root, &[])
}

pub(super) fn validate_except(root: &Path, ignored: &[&str]) -> Result<(), String> {
    let registered: Vec<Reference> = serde_json::from_str(&super::read(root, INVENTORY)?)
        .map_err(|error| format!("{INVENTORY}: {error}"))?;
    let mut expected = BTreeMap::new();
    for reference in registered {
        if ignored.contains(&reference.path.as_str()) {
            continue;
        }
        let key = (reference.path.clone(), reference.family.clone());
        if reference.occurrences == 0 || expected.insert(key, reference).is_some() {
            return Err(format!("{INVENTORY}: invalid or duplicate reference"));
        }
    }
    let mut checked = std::collections::BTreeSet::new();
    for reference in snapshot(root)? {
        if ignored.contains(&reference.path.as_str()) {
            continue;
        }
        if matches!(
            reference.family.as_str(),
            "runner configuration" | "action pin" | "toolchain"
        ) && checked.insert(reference.path.clone())
        {
            reject_competing_runner(root, &reference.path)?;
        }
        let key = (reference.path.clone(), reference.family.clone());
        if expected.remove(&key).as_ref() != Some(&reference) {
            return Err(format!(
                "{}: competing {} or unregistered projection drift",
                reference.path, reference.family
            ));
        }
    }
    if let Some(((path, family), _)) = expected.first_key_value() {
        return Err(format!("{path}: missing registered {family} projection"));
    }
    Ok(())
}

pub(super) fn refresh_projections(root: &Path, paths: &[&str]) -> Result<(), String> {
    validate_except(root, paths)?;
    let mut entries = Vec::<Reference>::from_iter(
        serde_json::from_str::<Vec<Reference>>(&super::read(root, INVENTORY)?)
            .map_err(|error| error.to_string())?
            .into_iter()
            .filter(|entry| !paths.contains(&entry.path.as_str())),
    );
    entries.extend(
        snapshot(root)?
            .into_iter()
            .filter(|entry| paths.contains(&entry.path.as_str())),
    );
    entries.sort_by(|left, right| (&left.path, &left.family).cmp(&(&right.path, &right.family)));
    let lines = entries
        .iter()
        .map(|entry| serde_json::to_string(entry).map(|line| format!("  {line}")))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    fs::write(
        root.join(INVENTORY),
        format!("[\n{}\n]\n", lines.join(",\n")),
    )
    .map_err(|error| error.to_string())?;
    validate(root)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decision_object_ids_are_distinct_from_time_values() {
        let repo = tempfile::tempdir().unwrap();
        let path = "tests/ci/guardrail/decisions/example.json";
        let file = repo.path().join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        let oid = "ed47b15450e61fd4d28bd3218362e2e0b67900d7";
        let record = format!("100644 blob {oid}\tsrc/lib.rs");
        let decision = |text: &str, rows: &str| {
            serde_json::to_string_pretty(&serde_json::json!({
                "id": "example", "baseline": "a".repeat(40),
                "requirement": format!("{text}\nOriginal sources:\n{rows}"),
                "paths": ["src/lib.rs"], "obligations": []
            }))
            .unwrap()
        };
        let source = decision("Check budget and RUNNER_TEMP", &record);
        fs::write(&file, &source).unwrap();
        let actual = snapshot(repo.path()).unwrap();
        let line = source
            .lines()
            .find(|line| line.contains(oid))
            .unwrap()
            .trim();
        assert_eq!(
            actual,
            vec![Reference {
                path: path.into(),
                family: "Git and temporary environment".into(),
                occurrences: 1,
                sha256: format!("{:x}", Sha256::digest(format!("{line}\n").as_bytes())),
            }]
        );
        for input in [
            decision("budget 900", &record),
            decision("timeout-minutes", &record),
            decision(&format!("budget {oid}"), &record),
            decision("budget", &format!("{record}\n{record}")),
            decision("budget", &record.replace("src/lib.rs", "src/main.rs")),
            decision("budget", &record.replace(oid, &"9000".repeat(10))),
            decision("budget", &record.replace("blob", "tree")),
            source.replace("example", "other"),
            source.replace("Check budget", "Check budget 900"),
            format!("budget {oid}"),
        ] {
            fs::write(&file, &input).unwrap();
            assert!(
                snapshot(repo.path())
                    .unwrap()
                    .iter()
                    .any(|entry| entry.family == "time budget"),
                "{input}"
            );
        }
        assert!(selected("budget 900", 0).contains(&"time budget"));
        assert_eq!(source_object_matches("example.json", &source), None);
    }

    #[test]
    fn prospective_object_metadata_preserves_independent_budget_values() {
        let path = "tests/ci/guardrail/decisions/example.json";
        let commit = "ed47b15450e61fd4d28bd3218362e2e0b67900d7";
        let tree = "a".repeat(40);
        let preimage = format!("{}900b", "a".repeat(60));
        let decisions = |checks: &str, preimage: &str| {
            serde_json::to_string_pretty(&serde_json::json!({
                "id": "example", "baseline": "a".repeat(40),
                "requirement": format!(
                    "Prospective documentation-only plan on {commit}, tree {tree}. {checks}. Exact preimages: src/lib.rs {preimage}."
                ),
                "paths": ["src/lib.rs"], "obligations": []
            }))
            .unwrap()
        };
        for (checks, preimage, expected) in [
            ("Run the existing budgets", preimage.as_str(), false),
            ("Run with a budget of 900 seconds", preimage.as_str(), true),
            ("Run with timeout-minutes", preimage.as_str(), true),
            ("Run the existing budgets", "900", true),
        ] {
            let source = decisions(checks, preimage);
            let (row, matches) = source_object_matches(path, &source).unwrap();
            let line = source.lines().nth(row).unwrap();
            assert_eq!(selected(line, matches).contains(&"time budget"), expected);
        }
    }

    #[test]
    fn decision_checksums_do_not_consume_actual_budget_tokens() {
        let repo = tempfile::tempdir().unwrap();
        let path = "tests/ci/guardrail/decisions/example.json";
        let file = repo.path().join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        let checksum = format!("{}900{}", "a".repeat(30), "b".repeat(31));
        let original = format!("100644 blob {}\tsrc/lib.rs", "a".repeat(40));
        for (requirement, expected) in [
            (
                format!("Use SHA-256 {checksum}; keep original timeouts."),
                false,
            ),
            (format!("Keep duration policy. sha256:{checksum}"), false),
            (
                format!("Use SHA256={checksum} with a budget of 900 seconds."),
                true,
            ),
            (
                format!("Use SHA-256 {checksum} with timeout-minutes."),
                true,
            ),
            (
                format!(
                    "Use SHA-256 {} and keep original deadlines.",
                    &checksum[..63]
                ),
                true,
            ),
            (
                format!("Use SHA-256 {checksum}z and keep original deadlines."),
                true,
            ),
            (
                format!(
                    "Use SHA-256 {} and keep original deadlines.",
                    checksum.to_uppercase()
                ),
                true,
            ),
            (
                format!("Keep the budget; ordinary identifier {checksum}."),
                true,
            ),
            (
                format!(
                    "Use SHA-256 {} and keep original timeouts.",
                    "9000".repeat(16)
                ),
                true,
            ),
            (
                format!("Use SHA-256 {checksum} and keep budgets.\nOriginal sources:\n{original}"),
                false,
            ),
        ] {
            let decision = serde_json::to_string_pretty(&serde_json::json!({
                "id": "example", "baseline": "a".repeat(40), "requirement": requirement,
                "paths": ["src/lib.rs"], "obligations": []
            }))
            .unwrap();
            fs::write(&file, decision).unwrap();
            assert_eq!(
                snapshot(repo.path())
                    .unwrap()
                    .iter()
                    .any(|entry| entry.family == "time budget"),
                expected,
                "{requirement}"
            );
        }
    }

    #[test]
    fn budget_owners_are_exactly_bound() {
        let repo = tempfile::tempdir().unwrap();
        let files = [
            (
                "crates/cockpit-protocol/src/verification_timeout_rule.rs",
                "macro_rules! limit { () => { 900_u64 }; }",
            ),
            (
                "tests/ci/hci_formal_budget.rs",
                "pub const fn formal_budget() -> u64 { 900 }",
            ),
        ];
        for (path, source) in files {
            let target = repo.path().join(path);
            fs::create_dir_all(target.parent().unwrap()).unwrap();
            fs::write(target, source).unwrap();
        }
        let actual = snapshot(repo.path()).unwrap();
        for (path, _) in files {
            assert!(
                actual
                    .iter()
                    .any(|entry| entry.path == path && entry.family == "time budget"),
                "{path}"
            );
        }
        let path = repo.path().join(files[0].0);
        fs::write(path, files[0].1.replace("900_u64", "901_u64")).unwrap();
        assert_ne!(actual, snapshot(repo.path()).unwrap());
    }
}
