use cockpit_verification::parity_inputs::{
    governance_rows, governance_status_cell, inputs, registration_tokens, status_frontmatter,
    status_rows,
};
use cockpit_verification::promotion_projection::{
    ProjectionReferences, bounded_status_projection, planned_changes, projection_documents,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    env,
    fmt::Write,
    fs,
    io::{self, BufRead, Write as IoWrite},
    path::{Component, Path},
    process::ExitCode,
};

fn usage() -> ExitCode {
    eprintln!("usage: cockpit-parity-inputs REPOSITORY");
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    let Some(repo) = args.next() else {
        return usage();
    };
    let root = Path::new(&repo);
    let options = (args.next(), args.next());
    if matches!(&options, (Some(mode), None) if mode == "--promotion-item-report") {
        return match promotion_item_report() {
            Ok(report) => {
                println!("{report}");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        };
    }
    if matches!(&options, (Some(mode), None) if mode == "--promotion-check-report") {
        return match promotion_check_report() {
            Ok(report) => {
                println!("{report}");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        };
    }
    if matches!(&options, (Some(mode), None) if mode == "--status-frontmatter-session") {
        return match status_document_inputs_session(root) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        };
    }
    let output = match options {
        (None, None) => inputs(root),
        (Some(mode), None) if mode == "--registration-tokens" => registration_tokens(root)
            .map(|tokens| Value::Array(tokens.into_iter().map(Value::String).collect())),
        (Some(mode), None) if mode == "--status-frontmatter" => status_document_inputs(root),
        (Some(mode), None) if mode == "--governance-rows" => {
            governance_rows(root).and_then(|(rows, missing)| {
                let statuses: BTreeMap<_, _> = rows
                    .values()
                    .flat_map(BTreeMap::values)
                    .map(|line| (line, governance_status_cell(line)))
                    .collect();
                serde_json::to_value((&rows, missing, statuses)).map_err(|error| error.to_string())
            })
        }
        (Some(mode), None) if mode == "--status-rows" => status_rows(root)
            .and_then(|result| serde_json::to_value(result).map_err(|error| error.to_string())),
        (Some(mode), None) if mode == "--promotion-projection" => projection(root, false),
        (Some(mode), None) if mode == "--promotion-documents" => projection(root, true),
        (Some(mode), None) if mode == "--bounded-status-projection" => bounded_status_scope(),
        _ => return usage(),
    };
    match output {
        Ok(value) => {
            println!("{value}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum StatusDocumentInputs {
    Text(Vec<Option<String>>),
    Paths(StatusDocumentPaths),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StatusDocumentPaths {
    files: Vec<String>,
}

fn status_document_inputs(root: &Path) -> Result<Value, String> {
    status_document_inputs_from_reader(root, io::stdin().lock())
}

fn status_document_inputs_session(root: &Path) -> Result<(), String> {
    let stdin = io::stdin();
    let mut input = stdin.lock();
    let stdout = io::stdout();
    let mut output = stdout.lock();
    let mut line = String::new();
    loop {
        line.clear();
        if input
            .read_line(&mut line)
            .map_err(|error| format!("could not read status frontmatter request: {error}"))?
            == 0
        {
            return Ok(());
        }
        let result = status_document_inputs_from_reader(root, line.as_bytes())?;
        serde_json::to_writer(&mut output, &result).map_err(|error| error.to_string())?;
        output.write_all(b"\n").map_err(|error| error.to_string())?;
        output.flush().map_err(|error| error.to_string())?;
    }
}

fn status_document_inputs_from_reader(root: &Path, reader: impl io::Read) -> Result<Value, String> {
    let request: StatusDocumentInputs = serde_json::from_reader(reader)
        .map_err(|error| format!("invalid status frontmatter input: {error}"))?;
    let documents = match request {
        StatusDocumentInputs::Text(documents) => documents,
        StatusDocumentInputs::Paths(request) => {
            let directory = root.join("docs/work-items");
            request
                .files
                .into_iter()
                .map(|name| {
                    let path = Path::new(&name);
                    if !matches!(path.components().next(), Some(Component::Normal(_)))
                        || path.file_name().and_then(|file| file.to_str()) != Some(name.as_str())
                        || !name.starts_with("WI-")
                        || !name.ends_with(".md")
                    {
                        return Err("expected a Work Item Markdown filename".to_owned());
                    }
                    let path = directory.join(path);
                    match fs::read_to_string(&path) {
                        Ok(text) => Ok(Some(text)),
                        Err(error) if error.kind() == io::ErrorKind::InvalidData => {
                            Err(format!("{}: {error}", path.display()))
                        }
                        Err(_) => Ok(None),
                    }
                })
                .collect::<Result<Vec<_>, _>>()?
        }
    };
    let fields: Vec<_> = documents
        .iter()
        .map(|document| document.as_deref().and_then(status_frontmatter))
        .collect();
    serde_json::to_value(fields).map_err(|error| error.to_string())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PromotionCheckReportInput {
    excluded_before_policy_effective_at: usize,
    reports: Vec<PromotionCheckItem>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PromotionCheckItem {
    changed_paths: Vec<String>,
    mode: String,
    state: String,
    terminal_evidence: PromotionCheckEvidence,
    work_item_id: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PromotionCheckEvidence {
    archive: String,
    close: Option<String>,
    finalization: Option<String>,
    verification: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PromotionCheckReport {
    checked: usize,
    excluded_before_policy_effective_at: usize,
    reports: Vec<PromotionCheckItem>,
    state: &'static str,
}

fn promotion_check_report() -> Result<String, String> {
    let input: PromotionCheckReportInput = serde_json::from_reader(io::stdin().lock())
        .map_err(|error| format!("invalid promotion check report input: {error}"))?;
    let report = serde_json::to_string_pretty(&PromotionCheckReport {
        checked: input.reports.len(),
        excluded_before_policy_effective_at: input.excluded_before_policy_effective_at,
        reports: input.reports,
        state: "current",
    })
    .map_err(|error| error.to_string())?;
    ascii_json(&report)
}

fn promotion_item_report() -> Result<String, String> {
    let report: PromotionCheckItem = serde_json::from_reader(io::stdin().lock())
        .map_err(|error| format!("invalid promotion item report input: {error}"))?;
    let report = serde_json::to_string_pretty(&report).map_err(|error| error.to_string())?;
    ascii_json(&report)
}

fn ascii_json(value: &str) -> Result<String, String> {
    let mut ascii = String::with_capacity(value.len());
    for character in value.chars() {
        if character < '\u{7f}' {
            ascii.push(character);
        } else {
            for unit in character.encode_utf16(&mut [0; 2]) {
                write!(&mut ascii, "\\u{unit:04x}").map_err(|error| error.to_string())?;
            }
        }
    }
    Ok(ascii)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BoundedStatusScope {
    work_item_id: String,
    scope: Value,
}

fn bounded_status_scope() -> Result<Value, String> {
    let request: BoundedStatusScope = serde_json::from_reader(io::stdin().lock())
        .map_err(|error| format!("invalid bounded status scope input: {error}"))?;
    Ok(Value::Bool(bounded_status_projection(
        &request.work_item_id,
        &request.scope,
    )))
}

fn projection(root: &Path, include_current: bool) -> Result<Value, String> {
    let references: ProjectionReferences = serde_json::from_reader(io::stdin().lock())
        .map_err(|error| format!("invalid promotion projection references: {error}"))?;
    if include_current {
        projection_documents(root, &references).and_then(|documents| {
            serde_json::to_value(documents).map_err(|error| error.to_string())
        })
    } else {
        planned_changes(root, &references)
            .and_then(|changes| serde_json::to_value(changes).map_err(|error| error.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::{inputs, registration_tokens};
    use cockpit_verification::parity_inputs::{PARITY_PAGES, cells};
    use serde_json::json;
    use std::fs;

    fn repository() -> tempfile::TempDir {
        let repository = tempfile::tempdir().unwrap();
        fs::create_dir_all(repository.path().join("docs/reference")).unwrap();
        repository
    }

    #[test]
    fn governance_status_cell_reads_only_the_status_column() {
        for (line, expected) in [
            (
                "| WI-023 | In progress | Implemented in notes |",
                Some("In progress"),
            ),
            ("| WI-023 |\u{1f}已实现\u{1f}| notes |", Some("已实现")),
            ("| WI-023 | | Implemented in notes |", None),
            ("| WI-023 |", None),
        ] {
            assert_eq!(super::governance_status_cell(line), expected, "{line:?}");
        }
    }

    #[test]
    fn governance_preserves_latest_raw_row_and_missing_pages() {
        let repository = repository();
        let english = PARITY_PAGES[0];
        let rows = concat!(
            "| wi-023 — old | Pending | duplicate |\r\n",
            " outside | WI-023 | Implemented | tail  \u{85}",
            "| WI-023A-example — full | Pending | third |\n",
            "| malformed without a closing separator",
        );
        fs::write(repository.path().join(english), rows).unwrap();
        fs::create_dir(repository.path().join(PARITY_PAGES[1])).unwrap();
        let (rows, missing) = super::governance_rows(repository.path()).unwrap();
        assert_eq!(
            serde_json::to_value(rows).unwrap(),
            json!({
                "WI-023": {english: " outside | WI-023 | Implemented | tail  "},
                "WI-023A-example": {english: "| WI-023A-example — full | Pending | third |"}
            })
        );
        assert_eq!(missing, PARITY_PAGES[1..]);
        fs::write(repository.path().join(english), [0xff]).unwrap();
        let error = super::governance_rows(repository.path()).unwrap_err();
        assert!(error.contains(english), "{error}");
    }

    #[test]
    fn status_frontmatter_keeps_legacy_line_and_field_rules() {
        use cockpit_verification::parity_inputs::status_frontmatter;

        assert_eq!(
            serde_json::to_value(status_frontmatter(
                "---\r\nstatus: stale\r  nested: ignored\u{85}status: \u{1f}recovered\u{1f}\r\nworkItemId: WI-9-ordinary\r\n---\r\nstatus: body",
            ))
            .unwrap(),
            json!({"status": "recovered", "workItemId": "WI-9-ordinary"})
        );
        assert_eq!(status_frontmatter("---\nstatus: incomplete"), None);
        assert_eq!(status_frontmatter("ordinary markdown"), None);
        assert_eq!(status_frontmatter("---\n---\nbody").unwrap().len(), 0);
    }

    #[test]
    fn retains_all_table_cells_in_source_order() {
        assert_eq!(
            cells("heading\r\n left| a | b |right\u{2028}||\u{85}|\u{1f}中文 |\n|tail"),
            vec![vec!["a", "b"], vec![""], vec!["中文"]]
        );
    }

    #[test]
    fn preserves_three_locale_inventory_on_legacy_markdown() {
        let repository = repository();
        for (relative, content) in PARITY_PAGES.into_iter().zip([
            "# guide\r\n| Work Item | Status |\r| --- | --- |\n| WI-12z — sample | Implemented |",
            "| WI-29 — 例 | \u{1f}已实现\u{1f} |\u{85}||\u{2028}|not-a-row",
            "outside | WI-31 — 例 | 復旧済み | tail\u{000b}| WI-31 — duplicate | 実装済み |",
        ]) {
            fs::write(repository.path().join(relative), content).unwrap();
        }
        assert_eq!(
            inputs(repository.path()).unwrap(),
            json!({
                "docs/reference/reference-parity.md": [
                    ["Work Item", "Status"],
                    ["---", "---"],
                    ["WI-12z — sample", "Implemented"],
                ],
                "docs/reference/reference-parity.zh-CN.md": [
                    ["WI-29 — 例", "已实现"],
                    [""],
                ],
                "docs/reference/reference-parity.ja.md": [
                    ["WI-31 — 例", "復旧済み"],
                    ["WI-31 — duplicate", "実装済み"],
                ],
            })
        );
    }

    #[test]
    fn distinguishes_missing_nonregular_and_empty_pages() {
        let repository = repository();
        fs::create_dir(repository.path().join(PARITY_PAGES[1])).unwrap();
        fs::write(repository.path().join(PARITY_PAGES[2]), "# no table\n").unwrap();
        assert_eq!(
            inputs(repository.path()).unwrap(),
            json!({
                "docs/reference/reference-parity.md": null,
                "docs/reference/reference-parity.zh-CN.md": null,
                "docs/reference/reference-parity.ja.md": [],
            })
        );
    }

    #[cfg(unix)]
    #[test]
    fn does_not_read_a_symlinked_parity_page() {
        use std::os::unix::fs::symlink;

        let repository = repository();
        let target = repository.path().join("not-a-parity-page.md");
        fs::write(&target, "| WI-12z | Implemented |\n").unwrap();
        symlink(&target, repository.path().join(PARITY_PAGES[0])).unwrap();
        symlink(
            repository.path().join("missing.md"),
            repository.path().join(PARITY_PAGES[1]),
        )
        .unwrap();
        assert_eq!(
            inputs(repository.path()).unwrap(),
            json!({
                "docs/reference/reference-parity.md": null,
                "docs/reference/reference-parity.zh-CN.md": null,
                "docs/reference/reference-parity.ja.md": null,
            })
        );
    }

    #[test]
    fn rejects_invalid_utf8_instead_of_emitting_a_partial_inventory() {
        let repository = repository();
        fs::write(
            repository.path().join(PARITY_PAGES[0]),
            "| WI-12z | Implemented |\n",
        )
        .unwrap();
        fs::write(
            repository.path().join(PARITY_PAGES[1]),
            b"| WI-29 | \xff |\n",
        )
        .unwrap();
        let error = inputs(repository.path()).unwrap_err();
        assert!(error.contains(PARITY_PAGES[1]), "{error}");
    }

    #[test]
    fn extracts_only_legacy_registration_tokens_with_no_promotion_inputs() {
        let repository = repository();
        for (relative, content) in PARITY_PAGES.into_iter().zip([
            "| WI-99Ab | ignored |\n| WI-9z Beta | ignored |\n| WI-90-suffix-- | ignored |",
            "| WI-10a-x\u{1f}标题 | ignored |\n| wi-44 | ignored |\n| WI-１２ | ignored |",
            "| WI-9z | duplicate |\n| WI-7 glued | ignored |\n| WI-20—joined | ignored |\n| WI-9--invalid | ignored |",
        ]) {
            fs::write(repository.path().join(relative), content).unwrap();
        }
        assert_eq!(
            registration_tokens(repository.path())
                .unwrap()
                .into_iter()
                .collect::<Vec<_>>(),
            ["WI-10a-x", "WI-7", "WI-90-suffix--", "WI-9z"]
        );
    }
}
