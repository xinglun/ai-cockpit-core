#[path = "../src/rust_source_comments.rs"]
mod rust_source_comments;

use rust_source_comments::{CommentScanError, rust_source_comment_and_doc_ranges};

fn comments(source: &str) -> Vec<&str> {
    rust_source_comment_and_doc_ranges(source)
        .unwrap()
        .into_iter()
        .map(|range| &source[range])
        .collect()
}

#[test]
fn ignores_comment_like_text_inside_rust_literals_and_attributes() {
    let source = r####"
#[doc(hidden)]
fn 例<'a>() {
    let _ = "https://example.invalid/*/"; // actual
    let _ = r###"// raw
/* raw */"###;
    let _ = b"// bytes";
    let _ = br#"/* raw bytes */"#;
    let _ = c"/* c string */";
    let _ = cr#"// raw C string"#;
    let _ = '/';
    let _ = b'/';
    let _ = r"/* leading marker */";
}
"####;
    assert_eq!(comments(source), ["// actual"]);
}

#[test]
fn reports_nested_comments_rustdoc_and_exact_notice_text() {
    let source = "\u{feff}// SPDX-License-Identifier: MIT\n//! crate docs\n/// item docs\nfn f() { /* ordinary /* nested */ body */ }\n/** other docs */ fn g() {}\n";
    assert_eq!(
        comments(source),
        [
            "// SPDX-License-Identifier: MIT",
            "//! crate docs",
            "/// item docs",
            "/* ordinary /* nested */ body */",
            "/** other docs */"
        ]
    );
}

#[test]
fn refuses_incomplete_source_rather_than_report_a_clean_file() {
    assert_eq!(
        rust_source_comment_and_doc_ranges("fn incomplete() {"),
        Err(CommentScanError::LexicalAnalysisUnavailable)
    );
}

#[test]
fn does_not_treat_a_shebang_as_a_comment_or_hide_an_inner_attribute() {
    assert_eq!(
        comments("#!/bin/tool --reference=https://example.invalid\n//! docs"),
        ["//! docs"]
    );
    assert_eq!(
        comments("#![allow(dead_code)]\n// actual\nfn main() {}"),
        ["// actual"]
    );
}

#[test]
fn identifies_doc_text_without_treating_rustdoc_controls_and_literals_as_notes() {
    let source = r##"#![doc = "crate explanation"]
#[doc = include_str!("README.md")]
#[doc(hidden)]
#[doc(cfg(feature = "default"))]
fn f() {
    let _ = r#"#[doc = "example"]"#;
}
#[r#doc = "raw identifier"]
fn g() {}
"##;
    assert_eq!(
        comments(source),
        [
            "#![doc = \"crate explanation\"]",
            "#[doc = include_str!(\"README.md\")]",
            "#[r#doc = \"raw identifier\"]",
        ]
    );
}
