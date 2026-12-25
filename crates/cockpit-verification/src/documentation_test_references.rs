use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Component, Path},
};

const TABLES: [&str; 3] = [
    "docs/reference/collaboration-invariant-coverage.md",
    "docs/reference/collaboration-invariant-coverage.ja.md",
    "docs/reference/collaboration-invariant-coverage.zh-CN.md",
];

const MAX_RUST_FILE_BYTES: u64 = 1024 * 1024;

type Declarations = BTreeMap<String, Result<BTreeSet<String>, String>>;

pub(super) fn check(root: &Path, findings: &mut Vec<String>) {
    let mut declarations = Declarations::new();
    for relative in TABLES {
        match fs::read_to_string(root.join(relative)) {
            Ok(text) => check_table(root, relative, &text, &mut declarations, findings),
            Err(error) => findings.push(format!("{relative}: cannot read coverage table: {error}")),
        }
    }
}

fn check_table(
    root: &Path,
    relative: &str,
    text: &str,
    declarations: &mut Declarations,
    findings: &mut Vec<String>,
) {
    let mut references = 0;
    for (line, row) in text.lines().enumerate() {
        let Some(row) = row.strip_prefix('|') else {
            continue;
        };
        let mut cells = row.split('|');
        let numbered = cells
            .next()
            .is_some_and(|cell| cell.trim().parse::<u8>().is_ok());
        let Some(cell) = cells.nth(2) else {
            continue;
        };
        let mut previous = None;
        let mut cited = false;
        for code in cell.split('`').skip(1).step_by(2) {
            let (source, function) = if let Some(function) = code.strip_prefix("::") {
                cited = true;
                let Some(source) = previous else {
                    findings.push(format!("{relative}:{}: orphan test name {code}", line + 1));
                    continue;
                };
                (source, Some(function))
            } else {
                let (path, function) = code
                    .split_once("::")
                    .map_or((code, None), |(path, function)| (path, Some(function)));
                if !path.starts_with("crates/") {
                    continue;
                }
                cited = true;
                if !path.ends_with(".rs") {
                    findings.push(format!(
                        "{relative}:{}: invalid Rust source reference {path}",
                        line + 1
                    ));
                    continue;
                }
                previous = Some(path);
                (path, function)
            };
            references += 1;
            let names = declarations
                .entry(source.to_owned())
                .or_insert_with(|| source_declarations(root, source));
            let subject = format!("{relative}:{}", line + 1);
            match names {
                Ok(names) if function.is_some_and(|function| !names.contains(function)) => {
                    findings.push(format!(
                        "{subject}: missing Rust declaration {source}::{}",
                        function.unwrap_or_default()
                    ));
                }
                Err(error) => findings.push(format!("{subject}: cannot check {source}: {error}")),
                _ => {}
            }
        }
        if numbered && !cited {
            findings.push(format!(
                "{relative}:{}: invariant row has no Rust reference",
                line + 1
            ));
        }
    }
    if references == 0 {
        findings.push(format!("{relative}: coverage table has no Rust references"));
    }
}

fn source_declarations(root: &Path, source: &str) -> Result<BTreeSet<String>, String> {
    let relative = Path::new(source);
    if !relative
        .components()
        .all(|part| matches!(part, Component::Normal(_)))
    {
        return Err("source reference must be repository-relative and normalized".to_owned());
    }
    let root = root.canonicalize().map_err(|error| error.to_string())?;
    let path = root.join(relative);
    if path.canonicalize().map_err(|error| error.to_string())? != path {
        return Err("source reference resolves through a symlink".to_owned());
    }
    let metadata = path.metadata().map_err(|error| error.to_string())?;
    if !metadata.is_file() || metadata.len() > MAX_RUST_FILE_BYTES {
        return Err("source reference must be a regular Rust file no larger than 1 MiB".to_owned());
    }
    let text = fs::read_to_string(path).map_err(|error| error.to_string())?;
    let syntax = syn::parse_file(&text).map_err(|error| error.to_string())?;
    let mut names = BTreeSet::new();
    collect_functions(&syntax.items, "", &mut names);
    Ok(names)
}

fn collect_functions(items: &[syn::Item], prefix: &str, names: &mut BTreeSet<String>) {
    for item in items {
        match item {
            syn::Item::Fn(function) => {
                names.insert(format!("{prefix}{}", function.sig.ident));
            }
            syn::Item::Mod(module) => {
                if let Some((_, items)) = &module.content {
                    collect_functions(items, &format!("{prefix}{}::", module.ident), names);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_lookalikes_and_checks_shorthand_and_module_names_in_the_same_row() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let file = "crates/sample/tests/sample.rs";
        fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
        fs::write(
            root.join(file),
            r#"
fn present() {}
mod parity { fn nested() {} }
const TEXT: &str = "fn misleading() {}";
"#,
        )
        .unwrap();
        let mut findings = Vec::new();
        let row = format!(
            "| 1 | claim | yes | `{file}::present` `::parity::nested` `::misleading` | text |\n| 2 | claim | yes | `::present` | text |\n| 3 | claim | yes | missing | text |"
        );
        check_table(
            root,
            "coverage.md",
            &row,
            &mut BTreeMap::new(),
            &mut findings,
        );
        assert_eq!(findings.len(), 3);
        assert!(findings[0].contains("missing Rust declaration"));
        assert!(findings[0].ends_with("::misleading"));
        assert!(findings[1].contains("orphan test name"));
        assert!(findings[2].contains("invariant row has no Rust reference"));
    }
}
