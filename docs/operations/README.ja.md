---
author: Ray
title: "Operations"
description: "AI Cockpit repository の運用、verify、recovery、upgrade、acceptance route。"
audience:
  - adopter
  - maintainer
status: current
authority: canonical
verificationGate: docs_acceptance
capabilityClaims:
  - repository_operations
---

# Operations

## 次の行動を選ぶ

- 何を続けられるかは[状態の読み方](../reference/how-to-read-cockpit-status.ja.md)で確認します。
- 人の判断が必要かは[最新の Outcome](../reference/outcome-report.ja.md)で確認します。
- 警告や失敗が出た場合は[トラブルシューティング](../reference/troubleshooting.ja.md)で次の手順を探します。
- [Capabilities and boundaries](../capabilities.ja.md) で governed Work Item sequence と stop condition を確認します。
- 正確な command と recovery の詳細は [Reference](../reference/README.ja.md) を参照します。
- 更新や切り戻しには [Runtime の更新手順](../reference/upgrade.ja.md#runtime-upgrade)、インストールする配布物の照合には [公開パッケージの確認](../release/distribution.ja.md)を使います。
- [バージョニング](../architecture/versioning.ja.md) で shared Runtime upgrade と明示的な repository migration を区別します。
- 測定または negative evidence は [パフォーマンス受入れ](../../tests/performance/README.ja.md) と [敵対的検証](../security/adversarial-validation.ja.md) を参照します。
- 旧リソースが隔離され、使用していた処理の停止を確認できない場合は、[誰の判断が必要で、何を続けられるか](../reference/cross-wi-coordination.ja.md#旧リソース予約の隔離)を確認してください。

公開パッケージのインストールが受け入れ確認済みかは、同じ配布物と対象環境の記録で判断します。記録がなければ確認待ちです。ソースからのビルドや簡易動作確認とは別です。

MCP では、人が次に何をするかは `work_item_outcome` で確認します。`work_item_get` は作業項目の機械処理向けデータです。

[Current route](../current/README.ja.md) | [Getting started](../getting-started/README.ja.md) |
[English](README.md) | [中文](README.zh-CN.md)
