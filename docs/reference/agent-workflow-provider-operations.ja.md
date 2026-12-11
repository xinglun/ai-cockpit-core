---
author: Ray
title: "Provider の引継ぎと終結復旧"
description: "Provider との引き継ぎを選び、別のチェックアウトでの終結復旧や置換済みレビューの後処理を安全に行う。"
audience:
  - adopter
  - contributor
  - maintainer
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
---

# Provider の引継ぎと終結復旧

[元の手順と経路](agent-workflow.ja.md) · [English](agent-workflow-provider-operations.md) · [简体中文](agent-workflow-provider-operations.zh-CN.md)

## Agent provider surface

Adapter はこれらの規則を repository-local に投影する薄い層であり、別の
policy engine ではありません。`agent install` は明示的かつ ownership 付きで
実行します。新しい Cursor の install は provider-native な
`.cursor/rules/ai-cockpit.mdc` を使用します。既に managed な
`.cursor/rules/ai-cockpit.md` がある repository では、upgrade で rename や
user file の上書きを行わず、legacy target を維持します。Runtime は
`AGENTS.md`、`CLAUDE.md`、`GEMINI.md`、Cursor rule、global provider/MCP
configuration を自動 install しません。

生成される managed section は、上記の Contract-first、pause、Summary、可視の
Outcome、closure の意味をそのまま伝えます。これは advisory な discovery
guidance であり、現在の governance state は常に明示的な Runtime query から
取得します。provider の prompt が authority を付与することはありません。

有効な historical verification evidence は Work Item の成果だけを証明し、Runtime が所有する ordinary cleanup binding を抑制してはなりません。成果の保証と、正確な branch/worktree cleanup identity は独立した事実であり、どちらも監査可能な形で残します。

## Cross-checkout closeout recovery

信頼できる archive、verification、provider、close evidence が一方の checkout にあり、同じ論理
repository の別 checkout に local projection がない場合は、まず
`work-item closeout-recovery-plan --repo <destination> --source-repo <source> --id <work-item>`
を実行します。これは読み取り専用で、checkout が異なること、Runtime repository identity、archived
Contract、verification evidence、close decision、finalization chain、provider facts を検証します。
remote URL の一致は repository identity の証明ではありません。歴史的な provider-bound item では、
archived Contract の `resourceContext` が `null` でも effective archived resource context を検証します。

検証済み evidence を取り込むのは別の `work-item closeout-recover` write だけです。plan の
`allowed: true` は permission ではなく、正確な destination に対する現在の Runtime admission と
authorization が引き続き必要です。write は destination Work Item を lock し、source/destination
snapshot を再検証し、異なる bytes を上書きせず各 immutable file を原子的に install し、recovery
receipt を保存して結果 projection を検証した後、close decision を lifecycle commit marker として
最後に install します。失敗後も公開済み canonical path をすべて保持し、unlink で rollback しません。
close marker より前には正確な file が pending として残り、Work Item は未 close のままです。
公開後の確認失敗では committed または uncertain の結果があり得ます。status を再読し、同じ不変 bytes
で retry します。temporary file は proof ではありません。これは復旧可能な複数 file 操作であり、
単一の filesystem transaction ではありません。

MCP では読み取り専用の `work_item_closeout_recovery_plan`、明示 write の
`work_item_closeout_recover` を使います。両方に `workItemId` と絶対 path の `sourceRepo` が必要で、
MCP-bound repository が destination です。`tools/list` で schema を確認します。linked worktree と
independent clone のどちらも、Runtime が同じ論理 repository identity を検証した場合のみ対象です。
完了後、destination lifecycle projection が source と一致すること、source bytes が変わっていないことを
確認します。

## 置換された PR・MR の後処理

対象リポジトリーを GitHub や main ブランチに限定しません。置換記録と双方の Contract で、リポジトリー、旧・新のレビュー、設定済みの開発基線を特定します。GitHub の PR と GitLab の MR はそれぞれのホストで確認します。ホストや紐付けが未確認の場合は、確認すべき項目を提示し、リモートを変更しません。

実行前に `ai-cockpit work-item superseded-review-plan --repo . --id <置換前のID>` で対象を確認します。後継作業項目の開始時と事前確認のチェックリストに、同じ計画と、ホストまたは Git の取得先が未確定の場合の理由を表示します。置換前の単一作業項目の状態からも CLI／MCP で確認できます。`--observe` は状態確認のみです。`--close` は引き続き、後継作業項目について本人が承認した `close_superseded_review` と、明示したリポジトリー・基線を確認します。標準の GitHub／GitLab アダプターでは承認済みの正確な HEAD をクローズの条件にできないため、クローズ要求は送信しません。必要ならホスト上の旧 PR／MR を確認し、クローズ後は `--observe` で状態を更新します。この手順はマージ・再開・ブランチ削除・過去の記録の変更を行いません。

クローズ API に、ヘッドを条件とする原子的な更新はありません。権限は対象レビューに対して付与され、実行前後にヘッドと状態を観測します。結果が不明な場合は同じ対象を `--observe` で確認してください。試行記録によりクローズを再送しません。接続できない状態をクローズ済みとは扱いません。

Work Item 開始時の CLI/MCP 共通 `usageTracking` は、ホストに依存しない任意の記録方法を案内します。ホストは既存の usage record コマンドまたはツールで、当該 WI に帰属するイベントの計数を渡せます。共有セッションの総計を一つの WI に割り当てません。計数が取れなければ Agent は任意で `agent-estimate` を記録し、証跡に対象範囲を示します。不明な項目は null とし、Outcome では推定を報告値に加算しません。ホストの非公開ログは読み取らず、使用量の欠落で完了を止めません。

後継を作らずに撤回する場合は `work-item withdrawn-review` でアーカイブ済みレビューと現在の head を確認します。GitHub と GitLab はクローズ時に head を原子的に照合できないため、Cockpit は特定の head に限定された撤回要求を送信しません。撤回する場合はホスト上でレビューを確認して閉じ、その後プランを更新してください。ブランチやアーカイブ証跡は削除しません。
