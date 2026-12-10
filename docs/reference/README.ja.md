---
author: AI Cockpit maintainers
title: "Reference"
description: "利用者向け command、configuration、recovery reference。"
audience:
  - adopter
  - maintainer
  - reviewer
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
capabilityClaims:
  - reference_index
---

# Reference

まず [current reader route](../current/README.ja.md) と capability walkthrough を読み、その後で参照してください。
route index は一般利用者の journey と正確な machine-facing detail を分離します。

- [Getting started](../getting-started/README.ja.md) — install と最初の attach。
- [Features](../features/README.ja.md) — capability goal と boundary。
- [Operations](../operations/README.ja.md) — lifecycle、recovery、upgrade、acceptance。

- [Command reference](commands.ja.md) — command group、required binding、output behavior。
- [Configuration reference](configuration.ja.md) — `.ai/cockpit.toml`、profile、generated record。
- [Troubleshooting と recovery](troubleshooting.ja.md) — stop state と安全な次の action。
- [人間向け Outcome](outcome-report.ja.md) — 読みやすい結果、リスク、証拠、次の action。
- [協作不変量カバレッジ](collaboration-invariant-coverage.ja.md) — 十の協作言語不変量を既存の自動テストカバレッジへ対応付け、正確なテストを引用し、残る境界を示す。
- [協作言語契約](collaboration-language-contract.ja.md) — 交流の節目(開始、授権、検証、阻断/復旧、合併、Outcome、引き継ぎ)を既存の Runtime の事実へ対応付ける索引。
- [協作場景行列](collaboration-scenario-matrix.ja.md) — 状態と遷移から生成した協作場景行列。実観測・既存文書・人工構成の事例を明確に区別する。
- [Governance Profile](governance-profiles.ja.md) — リスクに応じた Light/Standard/Strict route と assurance boundary。
- [Cockpit Status の読み方](how-to-read-cockpit-status.ja.md) — 人向けの色、証拠、次の action の読み順。
- [Agent ワークフローとレビュー境界](agent-workflow.ja.md) — Work Item、Outcome、release、安全規則の本 project 向け適用。
- [Work Item スタイルガイド](work-item-style-guide.ja.md) — 人が所有する intent、scope、acceptance、実行可能な verification の指針。
- [C# stack adaptation](csharp-adaptation.ja.md) — 明示的な install boundary を持つ Rust-native C#/.NET adopter 対応。
- [Android fixture adaptation](android-fixture-adaptation.ja.md) — 明示的な install boundary を持つ file-by-file Rust-native Android fixture 対応。
- [Flutter fixture 適応](flutter-fixture-adaptation.ja.md) — 明示的な install boundary を持つ file-by-file Rust-native Flutter fixture 対応。
- [iOS Swift Package fixture 適応](ios-swift-fixture-adaptation.ja.md) — 明示的な install boundary を持つ file-by-file Rust-native Swift Package 対応。
- [Python fixture 適応](python-fixture-adaptation.ja.md) — 明示的な install boundary を持つ file-by-file Rust-native Python fixture 対応。
- [TypeScript Web fixture 適応](typescript-fixture-adaptation.ja.md) — 明示的な install boundary を持つ file-by-file Rust-native TypeScript/Web fixture 対応。
- [Mixed-monorepo fixture 適応](mixed-monorepo-fixture-adaptation.ja.md) — toolchain をコピーせず mixed Python/Node sample の Rust-native boundary を file-by-file で記録します。
- [Verification route](verification-route.ja.md) — 型付き stage、直交する tier/assurance、計画、レシート、CI 境界。
- [実装 Knowledge](implementation-knowledge.ja.md) — 決定的で evidence-bound な record と query の境界。
- [Input trust data flow](input-trust-dataflow.ja.md) — provenance 分類と fail-closed な input 処理。
- [Installed Runtime lifecycle](installed-lifecycle.ja.md) — shared Runtime の install、attach、upgrade、rollback 境界。
- [Instruction traceability](instruction-traceability.ja.md) — source path、Work Item、evidence、close の関係。
- [Verification evidence reuse Runtime](verification-evidence-reuse-runtime.ja.md) — bounded planning、protected node、identity-bound receipt。
- [Verification evidence reuse の判断](verification-evidence-reuse.ja.md) — freshness binding、invalidation、測定可能な call-count 削減。
- [Verification fixture の境界](verification-fixture-boundary.ja.md) — isolated local fixture と evidence の限界。
- [Work Item Intelligence の統合境界](wiii-v2-integration-audit.ja.md) — read-only Rust projection と非 wire compatibility 境界。
- [性能測定とベースラインの状態](../performance/baseline.ja.md) — 現在の Runtime の測定方法と、ローカル観測と Release evidence の区別。
- [Work Item ライフサイクルのクローズ](work-item-lifecycle-closure.ja.md) — reviewed merge、archive、正確な cleanup、recovery。
- [Japanese capability assessment boundary](japanese-capability-assessment.ja.md) — 一般的な fluency を主張しない evidence-bound な多言語 coverage。
- [最終置換 acceptance](final-replacement-acceptance.ja.md) — 再現可能な conformance とコピーなしの境界。
- [Repository Protocol v1](../protocol/v1/specification.ja.md) — normative storage と receipt contract。

[Reference source parity](reference-parity.ja.md) は maintainer/reviewer 向けの比較資料です。
明示的な truth state を使い、adopter route の代わりでも実装履歴をコピーする許可でもありません。
