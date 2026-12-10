---
author: AI Cockpit maintainers
title: Input trust data flow
description: Repository content、tool output、generated interpretation の provenance-aware な扱い。
audience:
  - adopter
  - maintainer
  - reviewer
status: implemented
authority: translation
canonical: docs/reference/input-trust-dataflow.md
lastVerifiedBy: documentation-acceptance
capabilityClaims:
  - provenance_aware_observation
---

# Input trust data flow

[English](input-trust-dataflow.md) · [简体中文](input-trust-dataflow.zh-CN.md) · [日本語](input-trust-dataflow.ja.md)

AI Cockpit は repository content と tool output を authority ではなく、分類すべき input として扱います。Markdown の command らしい行、Issue の role claim、Agent が生成した結論は、観測されたという理由だけで permission や独立した evidence にはなりません。

## Rust-native provenance

Runtime は typed `FactOrigin`、`TraceableFact`、`TraceableDerivation` で限定された provenance を表します。主な origin は `Observed`、`Declared`、`Derived`、`External`、`Unknown` です。Snapshot fact、build detection、test output、repository document は repository と operation に追跡でき、derived signal は input reference と rule を保持します。

これは semantic parity であり、source JSON wire compatibility ではありません。Reference の Python trust module や provider authentication はコピーしません。

## 安全なルール

- Direct user instruction と repository policy は限定された operation の authority になり得ます。repository document、Issue、PR、web page、fixture、log は content または untrusted observation です。
- Tool output は data です。Agent の解釈は新しい独立 verification result ではありません。
- Cross-step では元の origin を保ち、derivation を追加します。後続 step が unknown や untrusted source を消すことはできません。
- Provenance の欠落、identity の矛盾、安全でない injection、高リスク境界の unknown/generated conclusion は local action を停止し、安全な代替または human review を示します。

Trust layer は人の認証、provider の検証、外部 merge/release の認可を行いません。これらは human decision、provider、enterprise evidence の外部境界です。

## 変更された Rust source の検査

`.rs` の変更では、repository signal は bounded な変更後 source と Git の added-line／hunk origin を読みます。変更された decoded string／byte literal、comment unit、および bounded な明示的文字列合成（`concat!`、静的 `format!`、単純な literal binding、同一 file の純粋な literal-return function）を検査します。変更された合成が参照する未変更 operand も含めます。無関係な literal が同じ file や hunk にあるだけでは連結しません。他の file type は従来の added-text rule を維持します。

絶対 path の `::serde_json::json!` object/array 構文だけを JSON として扱います。候補 signal を含む非修飾または同名の custom macro は `Unknown` です。対応 syntax 内では key/value を個別に検査し、無関係な sibling value を結合しません。一つの value 内では static な `concat!`、単純な static `format!`、純粋な literal binding を解決します。完全な static injection は finding、dynamic または未対応の候補は `Unknown` です。`.join()` を path composition として扱うのは、絶対型 `::std::path::Path`／`::std::path::PathBuf`、対応する絶対 constructor、または有界な local binding によって receiver を証明できる場合だけです。非修飾 alias、receiver 不明、string collection の join、`push_str` は曖昧なままです。これは有界 syntax の分類であり、依存 crate の source／実装を独立認証するものではありません。

file 全体の lexical boundary pass は、source size と token 数に独立した上限を持ちます。16,384-token semantic budget は変更された semantic item に適用し、source 全体には適用しません。変更行を含む隣接 line-comment context も別途有界です。必要な上限超過や関連 context の欠落は `Unknown` になります。他の file type は従来の added-text rule を維持します。

Source、origin、syntax、または関連する動的合成を確実に解決できない場合、結果は安全ではなく `Unknown` です。完全な source がない bounded patch は instruction／危険操作の候補がない場合に限り clean と検査でき、直接確認できる強い攻撃 literal は finding のままです。この分類は Runtime quality gate の evidence であり、Contract 変更や merge／release の権限ではありません。

## Adopter repository

Attach した Runtime は同じ fail-closed ルールを継承しますが、fact と evidence は repository ごとに隔離されます。すべての call は明示的な `--repo` を要求し、global current project や共有 provenance state はありません。
