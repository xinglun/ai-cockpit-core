---
author: AI Cockpit maintainers
title: "Outcome の引き渡しと cleanup の境界"
description: "協作言語契約の Outcome 引き渡し、実行結果と cleanup、再試行の境界。"
audience:
  - adopter
  - contributor
  - maintainer
  - reviewer
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
---

# Outcome の引き渡しと cleanup の境界

[協作言語契約](collaboration-language-contract.ja.md#6-outcome) · [English](collaboration-language-contract.md#6-outcome) · [简体中文](collaboration-language-contract.zh-CN.md#六outcome)

## 協作の節目

### 6. Outcome

- **トリガー/事実の出典**：`work-item outcome --repo <repo> --id <id>`（CLI）、または明示的な `workItemId` を伴うリポジトリ束縛の MCP `work_item_outcome` ツール。
- **理解すべき状態**：Outcome は終端の可視な引き渡しであり、折りたたまれたログ行や生の `work_item_get` の機械記録がその代わりになることは決してない。完全なフィールド順序、マーカーの意味、証拠の規則は[人間向け Outcome](outcome-report.md)で一度定義されており、ここでは繰り返さない。
- **示すべき情報**：`Outcome: 🟢/🟡/🔴` マーカーと、読者優先の順序で生成された全内容（タスク結果、完了した作業、発見された問題、発動した停止、解決された問題、リスク、未知事項、人による決定、検証と証拠、影響、次の action）——Agent はいずれの節も並べ替え・折りたたみ・省略してはならない。
- **人による決定が必要か**：マーカーによる；Outcome 自体が保留中の決定の有無とその内容を述べる。
- **各選択肢とその範囲**：Outcome 自体は新しい選択肢を導入しない；事実とすでに記録された決定（もしあれば）を報告するのみである。
- **次の一歩/停止境界**：`next action` フィールドが述べる内容そのもの。
- **欠落/誤解/取消への対処**：空の節は「未記録」または「未評価」として表示され、決して肯定的な事実としては表示されない；読者が緑の Verification 行をリリース完了と誤解した場合、正しい訂正方法は Outcome の文言を変えることではなく、四つに分離されたステータス行へ改めて注意を向けさせることである。

CLI と MCP の `collaboration` projection は schema version 2 を共有する。
`compositionState` は `executionOutcome` と `executionEvidenceComplete` から分離され、
`cleanupDisposition` は `cleaned`/`deferred`/`retained`/`failed`/`unknown` を示す。
コマンド実行は成功しても cleanup が deferred の v3 attempt は、
`compositionState: unknown`、`executionOutcome: passed`、
`cleanupDisposition: deferred` と表示され、実行失敗や再利用可能な終端結果とは扱われない。
legacy v1/v2 attempt の旧 `passed` boolean は表示互換のヒントに限られ、v3 の所有権と証拠がなければ再利用や retry を許可しない。

実行状態が `unknown`、または実行証拠が不完全な場合、それは合格を意味せず、
ノードの再利用も許可しない。cleanup の deferred も composition 成功や
ライフサイクルの `finish` ではない。projection は各事実を分けて示し、
Work Item の finish gate を置き換えない。現在の deferred-cleanup retry 方針は
意図的に限定されている。引数、依存関係、コマンド環境、宣言された入力パスを
持たない、保護されたシステム no-op `true` 一つだけを認め、有界な system utility
identity も要求する。Linux retry では、前の v3 attempt と receipt を現在の
repository、snapshot、command、environment、Runtime、generation、boot に結び、
前の supervisor が完全に reaped 済みであることも証明しなければならない。
retry は新しい attempt と worktree を作り、以前の結果を再利用せず、古い deferred
tree を保持する。owner、effects、source、binding が未知なら verifier の spawn 前に停止する。

これは `cargo` や任意のテストを一般に retry できるという意味ではない。
Cargo verification は通常の admission を得た初回実行としては実行できるが、
cleanup が deferred になれば終端成功ではなく、現在の deferred retry 方針は
Cargo の再実行を許可しない。非 Linux platform では Unix/Windows process-group
backend は `descendantsReapedToEchild` を主張しないため、Linux 専用の
deferred-tree proof は利用できない。この境界は通常の非 Linux supervisor 動作を変更しない。
