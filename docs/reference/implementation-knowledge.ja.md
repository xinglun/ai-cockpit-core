---
author: Ray
title: 実装 Knowledge
description: 完了した Work Item のための決定的で evidence-bound な Knowledge record。
audience:
  - adopter
  - maintainer
  - reviewer
status: current
authority: translation
canonical: docs/reference/implementation-knowledge.md
verificationGate: docs_acceptance
capabilityClaims:
  - evidence_bound_knowledge
---

# 実装 Knowledge

[English](implementation-knowledge.md) · [简体中文](implementation-knowledge.zh-CN.md) · [日本語](implementation-knowledge.ja.md)

実装 Knowledge は、検証済みで archive された Work Item から導出される projection です。Agent memory、第二の事実源、design authority ではありません。Authority は Contract、verification evidence、archive、最終 Outcome に残ります。

## Query

```text
ai-cockpit knowledge query --repo /path/to/repository \
  --topic <topic> --component <component> \
  --state archived --work-item-id <id>
```

`archived` は両バージョンのインデックスで投影された行の状態に一致します。この値だけでは検証、クローズ、デプロイ、後片付けの完了は確認できません。

指定した filter は AND で評価され、repository に bind された安定した record が返ります。`--v2` は truth state、confidence、evidence reference、unknown、snapshot digest を含む `KnowledgeV2Record` を選択します。明示的な Query は repository-local な `.ai/knowledge/` の derived index を materialize または rebuild することがあり、response の `projection.materialization`、`projection.path`、`projection.writeBoundary=repository-local-derived` で境界を示します。この write は新しい変更を authorize せず、Contract、evidence、archive、decision の authority を変更しません。

Lifecycle command は Knowledge を黙って materialize しません。index が欠落、破損、stale、不完全なら、明示的な Query path だけが archive source から rebuild と再検証を行うか、partial/unknown を明示します。source digest は cache validator に限られ、archive record が source of truth です。

## アーカイブ済み Work Item の事実

通常のインデックス検索では topic、component、state で絞り込めます。
CLI では `--v2` も指定できます。アーカイブの experience ビューには次の CLI を使います。

- 既知のアーカイブ: `ai-cockpit knowledge query --repo <repository> --experience --work-item-id <archived-id>`
- 対象範囲が重なるアーカイブ: `ai-cockpit knowledge query --repo <repository> --experience --context-work-item <active-id>`

MCP の `knowledge_query` には `{"view":"experience","workItemId":"<archived-id>"}`
または `{"view":"experience","contextWorkItemId":"<active-id>"}` を渡します。
コンテキストの指定には、CLI と MCP のどちらでも experience が必要です。
CLI の `--experience` は `--v2`、`--topic`、`--component`、`--state` と併用できません。
MCP の experience では `topic`、`component`、`state` を指定できません。

両方の除外範囲を適用します。範囲の重なりは手がかりであり、現在の適用可能性や
権限を証明しません。この表示は読み取り専用で、索引を作成しません。

問い合わせ時の HEAD、照合に使った現在の Contract digest、過去の検証
スナップショットを分けて表示します。重なりを証明できない場合、現在の Contract が
取得できない場合、照会中に範囲が変わった場合、上限に達した場合は部分結果です。
アーカイブだけで配布・完了・後片付けを確認したとはみなしません。

編集前の案内は初回に一度だけ現在の Work Item ID を提示し、起動時にアーカイブ、
索引や追加の Contract を読みません。明示的な照会時に最新の有効範囲を確認します。
完全な狭域検索で該当なしの場合だけ、同じリポジトリで一度だけ範囲を広げられます。
照会は開始条件でも承認でもありません。

範囲の変更が審査中の場合、現在の Work Item に基づく検索は候補を返さず、部分結果とします。この場合は検索範囲を広げません。有効な新範囲が承認されたときだけ、その範囲を編集する前に一度照会を案内します。再送、等価な範囲、説明文だけの変更では再通知せず、検索も自動実行しません。

## Reference source との差分

Reference は date、merged commit、`latestKnownRecord`、supersession filter も説明します。現在の Rust projection が公開するのは上記の repository-bound filter だけです。追加の次元は推測せず、この release の CLI/MCP contract には含めません。追加時は別の Contract、schema、test、三言語文書が必要です。

Knowledge は semantic search、vector retrieval、fuzzy recommendation、RAG ではありません。空の結果は未対応の証明ではなく、date、supersession、benefit は evidence に明記された場合だけ表示します。

## Shared Runtime と adopter

Runtime は共有できますが、各 query は明示的な `--repo` を要求します。index、record、evidence、adapter state は repository の `.ai/` に隔離されます。Adopter が継承するのは read-only の evidence boundary であり、reference の生成 record や Python/Make command ではありません。
