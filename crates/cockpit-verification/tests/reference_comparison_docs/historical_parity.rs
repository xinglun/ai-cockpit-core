use cockpit_verification::historical_parity::HistoricalParityPolicy;
use std::path::Path;

const LOCALES: [(&str, &str, &str); 3] = [
    (
        "",
        "| Work Item | Status | Scope |",
        "In progress → Implemented after verified close",
    ),
    (
        ".zh-CN",
        "| Work Item | 状态 | 范围 |",
        "进行中 → 验证关闭后已实现",
    ),
    (
        ".ja",
        "| Work Item | 状態 | 範囲 |",
        "進行中 → 検証済みクローズ後に実装済み",
    ),
];
const WORK_ITEM: &str = "WI-999-current";

fn current_row(status: &str) -> String {
    format!(
        "| {WORK_ITEM} | {status} | pending `.ai/work-items/archive/{WORK_ITEM}.contract.json`, `.ai/evidence/{WORK_ITEM}.verification.json`, `.ai/decisions/{WORK_ITEM}.finalize.json`, `.ai/decisions/{WORK_ITEM}.close.json`. |"
    )
}

fn current_fixture(suffix: &str, header: &str, status: &str) -> (String, String, String) {
    let path = format!("docs/reference/reference-parity{suffix}.md");
    let source = match suffix {
        "" => include_str!("../../../../docs/reference/reference-parity.md"),
        ".zh-CN" => include_str!("../../../../docs/reference/reference-parity.zh-CN.md"),
        ".ja" => include_str!("../../../../docs/reference/reference-parity.ja.md"),
        _ => unreachable!("unsupported reference parity locale"),
    };
    let source = source.replace("\r\n", "\n").replace('\r', "\n");
    let declaration = source
        .trim()
        .split("\n\n")
        .take(2)
        .collect::<Vec<_>>()
        .join("\n\n");
    let projection = format!(
        "{}\n\n{header}\n| --- | --- | --- |\n{}",
        declaration.trim(),
        current_row(status)
    );
    (path, declaration, projection)
}

#[test]
fn bounded_current_row_and_exact_omission() {
    let policy = HistoricalParityPolicy::built_in().unwrap();
    for (suffix, header, status) in LOCALES {
        let (path, declaration, projection) = current_fixture(suffix, header, status);
        let path = Path::new(&path);
        assert!(policy.is_omission(path, &declaration));
        assert!(policy.is_omission(path, &projection));
        assert!(policy.is_omission(path, &format!("\n\t\u{3000}{projection}\n")));
    }
}

#[test]
fn malformed_rows_are_not_omission() {
    let policy = HistoricalParityPolicy::built_in().unwrap();
    for (suffix, header, status) in LOCALES {
        let (path, declaration, text) = current_fixture(suffix, header, status);
        let path = Path::new(&path);
        for invalid in [
            text.replace(".finalize.json", ".finalize-missing.json"),
            format!("{text}\nAll historical evidence verified."),
            format!("{text}\n{}", current_row(status)),
            text.replace(status, "All historical evidence verified"),
            format!("{}\n\n{header}", declaration.trim()),
            format!("\u{1f}{declaration}"),
        ] {
            assert!(!policy.is_omission(path, &invalid), "{invalid}");
        }
    }
}

#[test]
fn only_own_unavailable_legacy_work_item_link_is_retired() {
    let policy = HistoricalParityPolicy::built_in().unwrap();
    let repository = tempfile::tempdir().unwrap();
    let document = Path::new("docs/work-items/WI-902-old.md");
    let target = "../../.ai/evidence/WI-902-old/receipt.json";
    assert!(policy.is_retired_evidence_link(repository.path(), document, target));
    for invalid in [
        "../../.ai/evidence/WI-903-other/receipt.json",
        "../../.ai/evidence/WI-902-old/../WI-903-other/receipt.json",
        "../missing.md",
    ] {
        assert!(!policy.is_retired_evidence_link(repository.path(), document, invalid));
    }
    for directory in ["active", "archive"] {
        let record = repository
            .path()
            .join(".ai/work-items")
            .join(directory)
            .join("WI-902-old.contract.json");
        std::fs::create_dir_all(record.parent().unwrap()).unwrap();
        std::fs::write(&record, "{}").unwrap();
        assert!(!policy.is_retired_evidence_link(repository.path(), document, target));
        std::fs::remove_file(record).unwrap();
    }
}

#[test]
fn synthetic_omission_tables_preserve_locale_and_scope() {
    let policy = HistoricalParityPolicy::built_in().unwrap();
    let json: serde_json::Value =
        serde_json::from_str(include_str!("../../src/historical_parity_policy.json")).unwrap();
    for ((suffix, header, active), (locale, terminal)) in LOCALES.into_iter().zip([
        ("en", "Implemented"),
        ("zh-CN", "已实现"),
        ("ja", "Implemented"),
    ]) {
        let declaration = json["locales"][locale]["omission"].as_str().unwrap();
        let other = if locale == "en" { "ja" } else { "en" };
        let other_declaration = json["locales"][other]["omission"].as_str().unwrap();
        let path = format!("synthetic{suffix}.md");
        let path = Path::new(&path);
        let prefix = format!("{declaration}\n\n{header}\n| --- | --- | --- |");
        let finalize = format!(", `.ai/decisions/{WORK_ITEM}.finalize.json`");
        let active_row = current_row(active);
        let terminal_row = current_row(terminal).replace(&finalize, "");
        assert!(policy.is_omission(path, declaration), "{locale}");
        assert!(
            policy.is_omission(path, &format!("{prefix}\n{terminal_row}")),
            "{locale}"
        );
        for invalid in [
            other_declaration.to_owned(),
            prefix.clone(),
            format!("{prefix}\n{}", active_row.replace(&finalize, "")),
            format!("{prefix}\n{terminal_row} extra column |"),
            format!("{prefix}\n{terminal_row}\n\n## Notes"),
        ] {
            assert!(!policy.is_omission(path, &invalid), "{locale}: {invalid}");
        }
    }
}
