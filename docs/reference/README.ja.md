---
author: Ray
title: "Reference"
description: "利用者向け command、configuration、recovery reference。"
audience:
  - adopter
  - maintainer
  - reviewer
status: current
authority: canonical
verificationGate: docs_acceptance
capabilityClaims:
  - reference_index
---

# Reference

コマンド、規則、証拠の境界を調べるためのページです。何を調べるか迷ったら、目的別の入口に戻れます。

## コマンドと設定

- [コマンド一覧](commands.ja.md) — 必須の指定と出力を確認する。
- [設定リファレンス](configuration.ja.md) — `.ai/cockpit.toml`、プロファイル、生成される記録。
- [Governance Profile](governance-profiles.ja.md) — リスクに応じた Light/Standard/Strict route と assurance boundary。
- [Work Item スタイルガイド](work-item-style-guide.ja.md) — 人が所有する intent、scope、acceptance、実行可能な verification の指針。
- [Agent ワークフローとレビュー境界](agent-workflow.ja.md) — Work Item、Outcome、release、安全規則の本 project 向け適用。

## 結果・復旧・検証証拠

- [状態の読み方](how-to-read-cockpit-status.ja.md) — 色、証拠、次に何をするか。
- [トラブルシューティングと復旧](troubleshooting.ja.md) — 症状から安全な次の手順を選ぶ。
- [人間向け Outcome](outcome-report.ja.md) — 読みやすい結果、リスク、証拠、次の action。
- [Work Item ライフサイクルのクローズ](work-item-lifecycle-closure.ja.md) — reviewed merge、archive、正確な cleanup、recovery。
- [Verification route](verification-route.ja.md) — 型付き stage、直交する tier/assurance、計画、レシート、CI 境界。
- [実装 Knowledge](implementation-knowledge.ja.md) — 決定的で evidence-bound な record と query の境界。
- [Verification evidence reuse Runtime](verification-evidence-reuse-runtime.ja.md) — bounded planning、protected node、identity-bound receipt。
- [Verification evidence reuse の判断](verification-evidence-reuse.ja.md) — freshness binding、invalidation、測定可能な call-count 削減。
- [Verification fixture の境界](verification-fixture-boundary.ja.md) — isolated local fixture と evidence の限界。
- [並行 Work Item の範囲・並行枠・引き継ぎ](parallel-work-items.ja.md)
- [Work Item 間の調整コマンドと書き込みの境界](cross-wi-coordination.ja.md)

## プロジェクトの適用例

- [C# stack adaptation](csharp-adaptation.ja.md) — 明示的な install boundary を持つ Rust-native C#/.NET adopter 対応。
- [Android fixture adaptation](android-fixture-adaptation.ja.md) — 明示的な install boundary を持つ file-by-file Rust-native Android fixture 対応。
- [Flutter fixture 適応](flutter-fixture-adaptation.ja.md) — 明示的な install boundary を持つ file-by-file Rust-native Flutter fixture 対応。
- [iOS Swift Package fixture 適応](ios-swift-fixture-adaptation.ja.md) — 明示的な install boundary を持つ file-by-file Rust-native Swift Package 対応。
- [Python fixture 適応](python-fixture-adaptation.ja.md) — 明示的な install boundary を持つ file-by-file Rust-native Python fixture 対応。
- [TypeScript Web fixture 適応](typescript-fixture-adaptation.ja.md) — 明示的な install boundary を持つ file-by-file Rust-native TypeScript/Web fixture 対応。
- [Mixed-monorepo fixture 適応](mixed-monorepo-fixture-adaptation.ja.md) — toolchain をコピーせず mixed Python/Node sample の Rust-native boundary を file-by-file で記録します。

## 保守・監査用の資料

保守と監査を担当する方向けです。Runtime の利用や公開版のインストールに必要な前提ではありません。

- [リリースの保守・配布ポリシー](../release/distribution.ja.md)
- [CI とリリースの証拠](ci-release-evidence.ja.md)
- [協働ルールのテスト範囲](collaboration-invariant-coverage.ja.md) — 十のルールと対応するテスト、未検証の境界。
- [人と Agent の伝え方](collaboration-language-contract.ja.md) — 開始、承認、検証、停止と復旧、マージ、結果、引き継ぎを Runtime の記録に対応付ける。
- [協働シナリオの一覧](collaboration-scenario-matrix.ja.md) — 実際に確認した事例、文書上の事例、設計上の事例を区別する。
- [Input trust data flow](input-trust-dataflow.ja.md) — provenance 分類と fail-closed な input 処理。
- [Installed Runtime lifecycle](installed-lifecycle.ja.md) — shared Runtime の install、attach、upgrade、rollback 境界。
- [Instruction traceability](instruction-traceability.ja.md) — source path、Work Item、evidence、close の関係。
- [Work Item Intelligence の統合境界](wiii-v2-integration-audit.ja.md) — read-only Rust projection と非 wire compatibility 境界。
- [性能測定とベースラインの状態](../performance/baseline.ja.md) — 現在の Runtime の測定方法と、ローカル観測と Release evidence の区別。
- [Japanese capability assessment boundary](japanese-capability-assessment.ja.md) — 一般的な fluency を主張しない evidence-bound な多言語 coverage。
- [最終置換 acceptance](final-replacement-acceptance.ja.md) — 再現可能な conformance とコピーなしの境界。
- [Repository Protocol v1](../protocol/v1/specification.ja.md) — normative storage と receipt contract。
- [参照元との比較記録（保守者用。現在の操作手順ではありません）](reference-parity.ja.md)

[文書ホーム](../README.ja.md) | [English](README.md) | [简体中文](README.zh-CN.md)
