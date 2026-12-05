---
author: AI Cockpit maintainers
title: "製品境界"
description: "AI Cockpit の責任範囲と adopter/provider に残る責任。"
audience:
  - adopter
  - maintainer
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
capabilityClaims:
  - product_boundary
---

# 製品境界

## 製品 identity

AI Cockpit は AI 支援開発のための Repository Governance Layer です。現在の唯一の
North Star は HCI（人間とコンピュータのインタラクション）です。使う人がシステムを
理解し、制御し、説明を受け、問題から回復できることを目指します。エラーゼロの約束
ではありません。校正された人間と agent の信頼はその対話の結果です。核心ルールは
Evidence over Self-Declaration です。

統治チェーンは次のとおりです。

```text
Evidence → Governance Decision → Human Control
```

## HCI の受け入れ基準

例外、停止、復旧のいずれの経路でも Core が取得可能な証拠を集め、既知と不明を分け、
許可済みで安全な復旧を実行します。業務上または安全上の判断を人が行う必要がある場合に限り、
状況と影響を一文で伝え、続行または安全な終了につながる少数の実行可能な選択肢を示します。
利用者がログを探したりコマンドを推測したり既知の情報を再入力したりせずに行動できることを確認します。
証拠と既存の人間の判断点を保持し、続行のために不明な結果を確定扱いしません。

## 対象範囲

- deterministic な repository observation
- bounded な Work Item Contract
- scope、authority、evidence、lifecycle decision
- fail-closed verification planning と evidence reuse
- repository 内の facts、decisions、evidence、knowledge projection
- CLI と read/verify MCP adapter

## 明示的な対象外

AI Cockpit は Agent Runtime、Workflow Engine、Security Sandbox、一般的な
prompt-injection detector、identity provider、compliance certificate、または
human review の代替ではありません。Provider identity、branch protection、
production isolation、署名、SBOM、provenance、enterprise policy は外部
evidence または adopter の責任です。

## アーキテクチャ制約

- binary path から Runtime root を推測しない。
- runtime code を対象 repository にコピーしない。
- Repository Protocol version と Runtime version を分離する。
- MCP と CLI は同じ application service を呼び、統治ルールを所有しない。
- human decision は workflow の問いを解決できるが、未検証 check を pass にしない。
