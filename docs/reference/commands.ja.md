---
author: AI Cockpit maintainers
title: "Command reference"
description: "現在の CLI command surface と mutation/evidence boundary。"
audience:
  - adopter
  - maintainer
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
capabilityClaims:
  - cli_commands
---

# Command reference

エージェント向けの `ai-cockpit help --format json` は公開 CLI の一覧を返します。`work-item status` のようなコマンドパスを末尾に付けると、そのコマンドだけを照会できます。出力は `schemaVersion: 1` の JSON オブジェクト 1 個で、リポジトリやネットワークは不要です。引数を説明するものであり、現在の呼び出し元の実行権限を示すものではありません。

<!-- AI_COCKPIT_PUBLIC_CLI:BEGIN -->
## 完全な CLI 一覧

現在の Clap command tree から生成。継承した global parameter と組み込み help/version 引数を含みます。意味は各 command の --help を確認してください。help [COMMAND]... は同じ公開 command path を使います。

<details>
<summary>完全な CLI 一覧</summary>

| コマンド | 引数名 | 公開コマンド別名 |
| --- | --- | --- |
| `ai-cockpit` | `--task-caller`, `-V / --version`, `-h / --help` |  |
| `ai-cockpit inspect` | `--json`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit preflight` | `--contract`, `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit observe` | `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit isolation-manifest` | `--check-containment-of`, `--mask-ancestors-of`, `--output`, `--paths-file`, `--root`, `--source-checkout-output`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit attach` | `--development-base`, `--list-development-bases`, `--non-interactive`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit status` | `--json`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit compatibility` | `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit migrate` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit migrate plan` | `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit migrate apply` | `--approved`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit start` | `--acceptance`, `--authority`, `--development-review`, `--goal`, `--id`, `--intent`, `--out-of-scope`, `--prepare`, `--repo`, `--required-evidence`, `--risk`, `--scenario-coverage`, `--scope`, `--source`, `--task-authorization`, `--task-caller`, `--verification`, `-h / --help` |  |
| `ai-cockpit checkpoint` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit finish` | `--id`, `--json`, `--language`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit archive` | `--id`, `--json`, `--language`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit archive-historical` | `--id`, `--json`, `--language`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit close` | `--actor`, `--authority-source`, `--decided-at`, `--evidence-ref`, `--human-decision`, `--id`, `--json`, `--language`, `--policy-ref`, `--reason`, `--repo`, `--resume-condition`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit verify` | `--archived-recovery`, `--args`, `--base-revision`, `--command`, `--fresh`, `--node`, `--plan-only`, `--repo`, `--stage`, `--task-caller`, `--timeout-seconds`, `--work-item`, `--workers`, `-h / --help` |  |
| `ai-cockpit gate` | `--base-revision`, `--contract`, `--repo`, `--report`, `--runner`, `--stage`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit gate-report` | `--repo`, `--report`, `--route-receipt`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit gate-plan` | `--base`, `--contract`, `--head`, `--hosted-verification-orchestration`, `--hosted-verification-repository`, `--manifest`, `--profile`, `--receipt`, `--repo`, `--risk`, `--stage`, `--task-caller`, `--validate-receipt`, `-h / --help` |  |
| `ai-cockpit local-gates` | `--base`, `--contract-gate-report`, `--contract`, `--expected-head`, `--final-candidate`, `--impact-receipt`, `--manifest`, `--profile`, `--repo`, `--report`, `--result`, `--risk`, `--route-receipt`, `--stage`, `--task-caller`, `--timeout-seconds`, `-h / --help` |  |
| `ai-cockpit impact-plan` | `--final-candidate`, `--manifest`, `--receipt`, `--repo`, `--route-receipt`, `--task-caller`, `--validate-receipt`, `-h / --help` |  |
| `ai-cockpit release-plan` | `--input`, `--output`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit evidence` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit evidence bundle` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit evidence bundle plan` | `--input`, `--repo`, `--task-caller`, `--work-item`, `-h / --help` |  |
| `ai-cockpit evidence import` | `--metadata`, `--raw`, `--repo`, `--task-caller`, `--work-item`, `-h / --help` |  |
| `ai-cockpit evidence observe` | `--metadata`, `--raw`, `--repo`, `--task-caller`, `--work-item`, `-h / --help` |  |
| `ai-cockpit evidence list` | `--repo`, `--task-caller`, `--work-item`, `-h / --help` |  |
| `ai-cockpit evidence list-observations` | `--repo`, `--task-caller`, `--work-item`, `-h / --help` |  |
| `ai-cockpit evidence policy` | `--classification`, `--disposal-action`, `--expires-at`, `--persistence`, `--repo`, `--retention-days`, `--task-caller`, `--work-item`, `-h / --help` |  |
| `ai-cockpit evidence purge-plan` | `--now-epoch-seconds`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit audit` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit audit cognitive-benefit` | `--binary`, `--check`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit audit export` | `--actor`, `--cursor`, `--display-timezone`, `--event-type`, `--from`, `--limit`, `--output`, `--repo`, `--reported-model`, `--task-caller`, `--to`, `--work-item-id`, `-h / --help` |  |
| `ai-cockpit audit query` | `--actor`, `--cursor`, `--display-timezone`, `--event-type`, `--from`, `--limit`, `--repo`, `--reported-model`, `--task-caller`, `--to`, `--work-item-id`, `-h / --help` |  |
| `ai-cockpit work-item` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item activation-recovery` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item activation-recovery plan` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item activation-recovery record` | `--id`, `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item new` | `--id`, `--mode`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item revalidate-amendment` | `--id`, `--reason`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item amend` | `--id`, `--input`, `--reason`, `--repo`, `--request`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item amendments` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item revalidate-archived` | `--actor`, `--authority-source`, `--evidence-ref`, `--id`, `--policy-ref`, `--reason`, `--repo`, `--resume-condition`, `--successor`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item approach` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item outcome` | `--delivery`, `--display-timezone`, `--id`, `--json`, `--language`, `--repo`, `--task-caller`, `--view`, `-h / --help` |  |
| `ai-cockpit work-item usage` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item usage import` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item usage record` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item material-review` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item material-review plan` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item material-review record` | `--id`, `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item authorization-manifest` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item authorization-manifest plan` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item authorization-manifest review` | `--manifest`, `--repo`, `--review`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item authorization-manifest start` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item authorization-manifest check` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item authorization-manifest outcome` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item authorization-manifest inspect` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item authorization-manifest terminate` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item authorization-manifest ledger` | `--manifest-digest`, `--repo`, `--task-caller`, `--work-item-id`, `-h / --help` |  |
| `ai-cockpit work-item reconcile-artifacts` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item retire` | `--id`, `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item superseded-review-plan` | `--close`, `--id`, `--observe`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item withdrawn-review` | `--apply`, `--confirm-url`, `--expected-head`, `--id`, `--reason`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item finalize-plan` | `--id`, `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item finalize` | `--id`, `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item finalize-verify` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item ordinary-cleanup` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item process-cleanup` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item finalize-recovery` | `--id`, `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item finalize-recovery-plan` | `--id`, `--merge-commit`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item legacy-closeout-source-plan` | `--id`, `--input`, `--repo`, `--source-repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item legacy-closeout-source-record` | `--id`, `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item closeout-recovery-plan` | `--id`, `--repo`, `--source-repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item closeout-recover` | `--id`, `--repo`, `--source-repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item status` | `--all`, `--authorization-request`, `--id`, `--json`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item inspect` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item declare` | `--conflicts-with`, `--depends-on`, `--id`, `--parallelizable`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item validate` | `--id`, `--json`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item controls` | `--id`, `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item recover` | `--id`, `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item reopen` | `--delegated`, `--id`, `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item scope-review` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item reopen-delegate` | `--id`, `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item recover-selected-successor-lineage` | `--id`, `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item boundary` | `--file`, `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item slot` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item slot acquire` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item slot release` | `--id`, `--lease-id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item slot list` | `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item coordination` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item coordination inspect` | `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item coordination register` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item coordination report-impact` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item coordination publish-outcome` | `--generation`, `--id`, `--outcome-id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item coordination request-pause` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item coordination pause-unknown-composition` | `--attempt`, `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item coordination track-unknown-composition` | `--attempt`, `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item coordination acknowledge` | `--repo`, `--request-id`, `--state`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item coordination resume` | `--generation`, `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item coordination recover` | `--consumer-generation`, `--consumer-work-item-id`, `--event-id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item coordination check-environment-drift` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item coordination record-environment-drift` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item composition` | `--generation`, `--id`, `--input`, `--repo`, `--retry-attempt`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit capability` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit capability show` | `--format`, `--language`, `--repo`, `--surface`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit diagnose` | `--repo`, `--task-caller`, `--work-item`, `-h / --help` |  |
| `ai-cockpit knowledge` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit knowledge query` | `--component`, `--repo`, `--state`, `--task-caller`, `--topic`, `--v2`, `--work-item-id`, `-h / --help` |  |
| `ai-cockpit profile` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit profile confirm` | `--args`, `--program`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit profile propose` | `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit mcp` | `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit doctor` | `--json`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit agent` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit agent first-start` | `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit agent gitlab-observe` | `--merge-request-iid`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit agent list` | `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit agent install` | `--provider`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit agent doctor` | `--json`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit agent repair` | `--provider`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit agent detach` | `--provider`, `--repo`, `--task-caller`, `-h / --help` |  |

</details>
<!-- AI_COCKPIT_PUBLIC_CLI:END -->

`work-item process-cleanup --repo <checkout> --id <wi>` は、その WI の Summary に
あるプロセス記録だけを確認し、子プロセスの識別情報を検証できる生存中の監督器に
期限付きの終了・回収を要求します。数値 PID と一時メールボックス名は記録の対応付け
にのみ使い、独立コマンドからのシグナル送信を許可しません。監督器の喪失、要求の
期限切れ、終了失敗、識別不能は Unknown として報告します。直接の子プロセスを回収
しても、すべての子孫の終了は証明できません。保持したハンドルによる回収経路は現在
macOS でのみ確立され、Linux と Windows は記録と Unknown の意味を共有します。
macOS の正式なコマンド成功は、この WI が登録・保有し、直接の Child の回収を確認した
プロセスだけを対象とします。receipt は `unmanagedDescendantsUnproved` を記録し、
Outcome は未登録の離脱した子孫プロセスの終了が未証明であることを示します。管理対象の
識別情報や回収が不明な場合は Unknown のままで、成功 receipt や再利用可能な node に
できません。


歴史互換は明示的かつ低 assurance でなければなりません。旧 shared-primary worktree の
記録は `historical.kind=shared_worktree_retained` と
`assurance=historical_low` を使えますが、primary repository worktree に束縛し、明示的な
human close decision を必要とします。PR のないローカル merge は
`historical.kind=direct_merge_no_pr`、`pullRequest.number=0`、
`historical://direct-merge/<mergeCommit>` URL を使えます。ただし実際の merge commit、2 つの
parent、base revision、repository identity、authority を束縛する必要があります。Runtime は
Git と照合し、PR を捏造しません。Readiness は `historicalDebt` と recovery action を示し、
pending-close は引き続き fail-closed です。

`historical` field がない legacy receipt でも、`provider=local`、Contract と receipt の
identity が一致し、両方の worktree path が Git の primary checkout に canonicalize され、
branch と clean worktree が retained のままの場合に限り、receipt を書き換えず
`shared_worktree_retained` projection を導出できます。結果は `historical_low` として
表示されます。external provider、linked worktree、context 欠落、または曖昧な topology は
引き続き fail-closed です。事実を導出できない場合は `finalize-recovery-plan` と明示的な
recovery receipt を使ってください。

新しい Work Item で成功した merge delivery を表す current finalization head は
`deleted` でなければなりません。明示的に close された未 merge の失敗 delivery は、
branch と worktree の削除、唯一の failure code `unmerged_pull_request`、merge commit
がないことを receipt が証明する場合に限り `abandoned` を使えます。`abandoned` は
失敗の terminal record であり、成功または merge 済みの governance projection では
ありません。`retained`、`blocked`、`unknown` の head は close decision を書く前に停止
します。唯一の狭い互換例外は、検証済みの歴史 `shared_worktree_retained` または
`direct_merge_no_pr` receipt です。これは primary worktree を保持できますが、
`assurance=historical_low`、明示的な human authority、repository に束縛された Git facts
が必要です。この例外は新しい Work Item には適用されず、歴史 evidence を provider
assurance に昇格させません。旧 Runtime が作った immutable record については、
`work-item finalize` が close 後に strict に bind された deleted transition を 1 件だけ
legacy reconciliation として append できます。この transition は closed root の path
と digest を束縛し、append-only cleanup observation として検証されます。close receipt は
書き換えません。

`work-item finalize` は最初の receipt を `.ai/decisions/<id>.finalize.json` に保存します。通常の PR receipt では `pullRequest.baseRevision` は provider が実際に比較した基準を保持します。`contractBaseRevision` のない旧 receipt は従来どおり archived Contract の不変な `baseRevision` と一致する必要があります。新しい receipt は `contractBaseRevision` を持てますが、その値は Contract base と一致しなければならず、provider の比較基準だけが異なることを明示できます。record と `finalize-verify` は binding の欠落・誤り・矛盾を拒否します。狭い歴史 `direct_merge_no_pr` 例外では、`pullRequest.baseRevision` を実際の merge commit の第一 parent に束縛し、不変な Contract base を `historical.contractBaseRevision` として記録します。この例外は provider の `contractBaseRevision` を使わず、歴史 assurance を昇格させません。receipt の `contractDigest` は正確な archived Contract を引き続き束縛します。`finalize-recovery-plan --merge-commit <sha>` は歴史記録の両方を決定論的に導出するため、bundled historical merge でも事実の変更や PR の捏造は不要です。archive 前の rebase では active Contract binding を更新し、archive 後は receipt/archive を書き換えず recovery を行います。その不変 root が存在する場合、typed transition envelope は一意な head の predecessor digest と次の sequence を束縛し、Runtime は `.finalize.<digest>.json` を追記します。`finalize-verify` は `headPath`、`headDigest`、`sequence` を返し、`close` はそれらを束縛します。receipt commit が整合した全 head を進めた場合、sequence-1 merge observation は `governanceAppendRevision` も束縛できます。Runtime は ancestor range が追加のみであることを要求します。同一 Work Item の通常 finalization receipt 以外で許可される evidence 追加は、固定 schema の完全な pair `.ai/evidence/<id>/quality-route-post-finalize.json` と `.ai/evidence/<id>/repository-gates-post-finalize.json` だけです。各 path は `A`-only の `100644` regular blob で、archived Contract、PR revision、route digest、manifest、profile、passing gate の binding は一致しなければなりません。この pair は evidence であって authority ではなく、必須の finalization receipt 追加を置き換えません。任意の evidence path や archive の変更を許可するものではありません。

すべての repository command は明示的な `--repo <path>` を受け取ります。record や
decision を作る command は stdout の JSON を維持します。`finish`、`archive`、`close`
は既定で localize された人間向け handoff を stderr にも表示し、各 `--json` はその
handoff だけを抑止します。`work-item outcome` は既定で stdout に人間向け handoff を
表示します。adapter は現在の会話言語に合わせて `--language en|zh|zh-CN|ja` を渡し、
未指定時は locale fallback を使います。機械処理には `--json` を指定します。
failed/unknown は pass ではありません。

| Group | Commands | Boundary |
| --- | --- | --- |
| Read-only | `inspect`、`observe`、`status`、`compatibility`、`migrate plan`、`capability show`、`diagnose`、`doctor` | repository state/evidence を読み、黙って修復しない。 |
| Derived projection | `knowledge query` | 明示的な query のみで repository-local `.ai/knowledge/` index を materialize/reuse し、`projection.writeBoundary=repository-local-derived` を返す。governance authority は変更しない。 |
| Setup | `attach`、`profile confirm`、`profile propose` | protocol state の作成/更新、profile の確認、read-only candidate の出力。 |
| Migration | `migrate apply --approved` | review 済みの repository schema migration だけを適用し、Runtime-bound migration receipt を作る。 |
| Governance write entry | `preflight` | Contract を評価して明示的な preflight projection を永続化する。同じ入力での再実行は冪等で `changedPaths` を返す。不完全・不確実な Contract は human-review yellow となり checkpoint を越えられない。 |
| Work Item | `work-item new`、`start`、`status`、`checkpoint`、`finish`、`archive`、`close`、`validate`、`controls`、`amend`、`amendments`、`activation-recovery`、`revalidate-amendment`、`recover`、`revalidate-archived`、`finalize-recovery`、`closeout-recovery-plan`、`closeout-recover`、`legacy-closeout-source-plan`、`legacy-closeout-source-record` | `amend --request` は理由と現 Contract digest に束縛された schema-aware 変更を適用し、`--input --reason` は旧来の追加専用 adapter として残ります。履歴 query は読み取り専用です。変更後は影響する evidence が無効化されるため、`work-item status` を確認し、Runtime が現在 admit する次の action に従ってください（通常は `run_preflight` ですが固定ではありません）。cross-checkout plan は読み取り専用で、recovery は別の明示的な write です。 |
| 明示的な使用量 | `work-item usage record --repo <path> --input <request.json>` | 現在の Runtime が `record_usage` を admit するときだけ strict な `UsageRecordRequest` を追記します。同一 request の replay は冪等です。provider/host の出所ラベルは申告であり、検証済み telemetry ではありません。`capability show --surface work-item-usage-record` は CLI/MCP parameter を読み取り専用で記述します。 |
| Material review | `work-item material-review plan --repo <path> --id <id>` / `work-item material-review record --repo <path> --id <id> --input <decision.json>` | `plan` は読み取り専用で、commit 済みかつ `.ai` 以外が clean な source snapshot の canonical request を返し、scanner Unknown を raw のまま示します。検証済み successor lineage では、predecessor が以前 review した正確な Unknown を read-only の参考 context として示すことがあります。これは Unknown を discharge せず、現在の request も満たしません。identity が変わったものは未解決のままです。`record` は Contract opt-in と新鮮な Runtime admission がある場合だけ typed decision を受け、immutable sidecar と Summary pointer に bind します。reviewer identity は self-declared で、本人認証・provider/host の証明・人による承認・release approval ではなく、Unknown を machine Clean に変えません。Stage 1 は opt-in がないため Unknown は discharge されません。`capability show --surface work-item-material-review-plan` と `--surface work-item-material-review-record` で両 transport を確認できます。 |
| Parallel Work Item | `work-item boundary`、`work-item declare`、`work-item slot acquire|release|list` | Contract の並列境界を bind し、repository-local slot を管理する。不明な場合は serialize する。 |
| Cross-Work-Item coordination | `work-item coordination inspect|register|report-impact|publish-outcome|request-pause|acknowledge|resume|recover|check-environment-drift|record-environment-drift` | inspect と drift check は読み取り専用です。drift の記録は影響 action 前の明示的な永続 write です。 |
| Verification | `verify` | bounded command を実行し evidence を記録する。Work Item に bind できる。 |
| External evidence | `evidence import`、`evidence list`、`evidence policy`、`evidence purge-plan` | exact provider bytes の bind、bounded persistence policy の宣言、または決定論的な非破壊 disposal plan の生成。 |
| Audit | `audit query`、`audit export`、`audit cognitive-benefit` | repository-bound event の query/export、または固定された Rust cognitive-benefit 評価を実行します。いずれも release 権限を与えません。 |
| Adapter | `agent list/install/doctor/repair/detach`、`mcp` | 明示的に選択した repository-local Agent adapter を管理し、または stdio で JSON-RPC を提供する。すべて `--repo` に bind する。 |

## Contract amendment と environment drift

現在の typed・digest-bound amendment には `work-item amend --request <request.json>`、
read-only history には `work-item amendments` を使います。CLI と MCP が受け付ける入力は、
それぞれ現在の command help と `tools/list` schema で確認し、他の transport の field を
推測して送信しないでください。宣言された caller metadata は host authentication ではなく、
人の `confirm_review` decision も記録しません。

Sensitive amendment により以前の preflight が stale になった場合、新しい `preflight` は Runtime が
admit したときだけ実行します。この preflight は現在の repository、Work Item、Contract digest、
repository snapshot に bind した pending review request を生成する場合があります。有効な recovery
retry が pending のままで、amendment が preflight を `not_run` に戻した場合も、この request 生成経路を
使えます。retry は amendment review の代わりになりません。request の生成は human decision を記録せず、
`confirm_review` でもありません。一致する identity-bound な human decision が記録されるまで、
verification と実行は引き続きブロックされます。

`work-item amend --repo <repo> --id <id> --request <request.json>` は
`schemaVersion`、一意な `changeId`、現在の `expectedContractDigest`、空でない
変更理由 `reason`、順序付き `changes` を持つ `ContractAmendmentRequest` を受け付けます。
`add`、`set`、`clear`、`remove`、`replace`、`reorder` を使えます。未知または保護された
path は拒否され、変更後の Contract 全体を検証します。digest 不一致は conflict となり、
自動 rebase しません。同じ request と `changeId` の再送は元の receipt を返します。
`work-item amendments` は追記専用履歴の読み取り専用 query です。

`check-environment-drift` は Runtime が観測した drift を読み取り専用で確認します。
`record-environment-drift` は Work Item と generation を指定して観測 event を共有 repository
state に明示的に保存します。環境 digest を caller から受け取りません。影響 action の前に
admission を更新し、無関係な action は個別の fresh admission がある場合だけ続行します。
recovery は resolution を追記し、event は削除しません。request-scoped observation ledger は
cross-process event bus ではありません。

## Cross-checkout Work Item closeout recovery

`work-item closeout-recovery-plan --repo <destination> --source-repo <source> --id <work-item>`
は読み取り専用です。source と destination が異なる checkout で、Runtime 上の同じ repository
identity に属することを確認し、archived Contract、verification evidence、close decision と
provider finalization binding を検証して、対象ファイルと digest を表示します。Contract の
`resourceContext` が `null` でも、archived Runtime resource-context record に provider binding が
あれば、その binding を検証しなければなりません。

`work-item closeout-recover` は同じ引数を受け取る明示的な write 操作です。source/destination
状態を再検証し、検証済み Work Item evidence だけを取り込み、source bytes を変更せず、競合する
destination bytes を拒否し、close decision を最後に install します。検出された race や write failure では、公開済みの全 canonical path を検査と同じ bytes の retry
のために保持し、rollback として削除しません。close marker 後の失敗は commit 済みまたは
状態不明と報告し、新しい status 読み取りが必要です。close
decision 前に process が中断すると、正確な immutable file が残る場合がありますが Work Item は
未 close のままで、retry は冪等です。これは複数ファイルを一括する filesystem transaction では
ありません。`allowed: true` は write authority を与えません。正確な destination に対する fresh
Runtime admission と authorization が必要です。

新 recovery は `.ai/decisions/<id>.cross-checkout-closeout-origin.json`（schemaVersion1）の後に
`.ai/decisions/<id>.cross-checkout-closeout-recovery.json`（schemaVersion2）を書きます。origin は
必須 receipt の正確なパスと版、repository/WI、canonical Contract、source snapshot、provider/Runtime、
元 close と完全な raw payload 一覧を結合し、receipt は実際の origin digest を一方向に参照します。
循環 hash や時間による失効はありません。必須証拠の欠落・不正形式・不一致・非通常ファイルは
`archived`、blocking、`close_decision_invalid` となり、status 終了0は close 成功を示しません。
同じ検証済み source からの retry で欠落証拠を復元し、履歴 bytes を保持します。回復済み checkout
も検証後に次の source にでき、destination は自分の検証済み事実から証拠を生成します。

ordinary close と origin がない旧 v1 receipt は以前の検証と不変 retry を保持し、自動移行しません。
旧唯一の receipt が既に消えた場合、元の recovery は推定できません。新 provenance をすべて消すと
独立した信頼 anchor はなく、任意の証拠消失の検出は主張しません。履歴の `not_ready` と
`historical_evidence_not_revalidated` を保持し、過去の検証を再実行・昇格しません。

不変 close が指定する履歴 provider head の結合を保持します。旧 Retained close 後は既存の
post-close reconciliation 規則に従う次の Deleted transition だけを許可し、完全な chain、
predecessor、sequence、repository/WI/provider/resource/Contract、履歴 Runtime と実際の cleanup
後条件を検証します。元の一覧に加えられる applicable decision は、その検証済みの正確なパス
だけです。次の source の採集前に cleanup が存在する場合、新 origin はその transition を
完全な一覧に含めます。元証拠の欠落・変更、fork、無関係な追加や未対応 head は closed を拒否します。

MCP は `work_item_closeout_recovery_plan`（読み取り専用）と
`work_item_closeout_recover`（明示 write）を提供します。両方に `workItemId` と絶対 path の
`sourceRepo` が必要で、MCP server が bind した repository が destination です。正確な schema は
`tools/list` で確認してください。

MCP は `work_item_amend`、`work_item_amendments`、`work_item_environment_drift` を公開します。
drift tool は読み取り専用の `action=check` と明示 write の `action=record` を分けます。
amendment 後の Contract には保護された `requiredRuntimeCapabilities` が記録されます。preflight は必須 capability に対応しない Runtime を action admission 前に拒否します。`tools/list` の実 schema を確認してください。

## 旧 v1 source の明示的な現時点登録

この独立 opt-in は、完全に読める旧 v1 closeout だけが対象です。現在の登録者の `explicit_attestation` を追加します。旧 producer の認証、元の時刻や bytes の変更、過去の検証の再実行、ordinary close・v2・未登録 v1 の自動移行は行いません。

```text
ai-cockpit work-item legacy-closeout-source-plan --repo <destination> --source-repo <absolute-independent-source> --id <id> --input <request.json>
ai-cockpit work-item legacy-closeout-source-record --repo <destination> --id <id> --input <exact-plan.json>
```

Plan は読み取り専用です。Register は独立した Git common directory、同じ論理 repository identity、完全な `sourceRevision` に commit された全 source bytes、および schemaVersion `1`、`operation: "register"`、`actor`、`authoritySource`、`reason`、明示的な `sourceAccepted: true` を要求します。Record は別途認可された write で、観測、固定した directory identity、source を再検証します。fresh Register または Extend plan は実行 Runtime と一致し、300 秒以内でなければなりません。制約付き resume と正確な committed replay にこの TTL はありません。`recordedAt` は read-only template の観測時刻、返された `publicationObservedAt` は公開の観測時刻です。write 前に元の正確な plan、埋め込まれた記録 bytes と digest を両 checkout の外で独立保存します。再構成した自己整合的 digest は元の binding の代わりになりません。

| operation | 入力と効果 |
| --- | --- |
| `register` | 完全な固定 source と現在の宣言。不変 root requirement R と registration G を準備します。R は正確な G bytes を決定的に含み、先に公開されます。 |
| `resume` | `originalRegistrationBytes` と `originalRequirementRawDigest`。元の履歴と残る root または有効な extension anchor を検証し、欠けた正確な R/G だけを復元します。source の再承認や元 source のオンライン維持は不要です。 |
| `extend` | 正確に serialize した typed `transitionBytes`、現在の `actor`、`authoritySource`、`reason`。唯一合法な Retained→Deleted transition T の前に extension E を固定します。root 登録前からある Deleted は元 inventory に含めます。 |
| `resume_extension` | `originalExtensionBytes` と `originalExtensionRawDigest`。元 root、履歴、追加条件を検証して固定 E/T だけを復元し、時刻・actor・Runtime metadata を再生成しません。 |

各 request は他 operation の field を拒否します。正確な committed retry は次の sequence の評価より先に元の結果を返します。通常 finalize と明示 record は同 WI lock の下で一つの guarded writer を共有します。canonical file は no-replace です。異なる bytes、非通常 file、依存欠落、fork、identity 不一致、resource 残存は fail closed になります。ASCII case alias も proof 義務を保持します。canonical proof の欠落・読取不可・競合は blocked ですが、alias の追加だけでは完全な canonical proof は無効になりません。raw と canonical digest は別々の義務です。

extension proof が不完全なら root 修復は `state: "pending"`、`rootState: "committed"` を返す場合があります。独立した元 binding で extension を修復するまで closed と scope 解放は blocked です。公開後の確認失敗は `commit_state_unknown` を返します。すべての canonical path を保持し、status を読み、正確な元 bytes でだけ retry します。公開済み proof を rollback として削除してはいけません。

MCP は `work_item_legacy_closeout_source_plan`（`workItemId`、任意の絶対 path `sourceRepo`、strict `request`）と `work_item_legacy_closeout_source_record`（`workItemId`、strict `plan`）を提供し、CLI と同じ repository service を使います。nested schema は `tools/list` で確認します。選択 inventory は 128 file / 4 MiB、入力と固定 plan は 8 MiB、MCP transport line は 16 MiB が上限です。依存 depth、反復 work、file read、directory enumeration にも有限 budget があり、超過は部分承認でなく error です。

完全登録後、元 source checkout は offline にできます。明示 external dependency の元の可用性要件は残ります。不正な canonical 名と ASCII case alias も proof 義務を保持します。ある登録世代の local anchor がすべて同時に消失・rollback した場合、独立した trusted registry なしには検出できません。後の extension の E/T を両方消し、以前の R/G が残る場合も含みます。その root は後の extension を記憶しません。独立保存した E の履歴は明示提出時だけ利用でき、status は外部 copy を自動発見しません。履歴の `not_ready` は履歴のままです。

## Important options

## MCP tool の使い方

Agent は次の順序で capability を発見します。repository-bound の stdio server を起動し、`initialize`、`tools/list` の順に呼び出し、schema に従った引数で tool を呼び出します。各 `tools/call` は repository に bind され、repository operation の前に unknown field、型違い、必須 field 欠落、競合する alias を拒否します。

| Tool | 引数 | 典型的な call |
| --- | --- | --- |
| `status`、`work_item_list`、`repository_observe`、`capability_show` | `{}`。`capability_show` は read-only interface description 用に `surface`、`format`、`language` も任意で受け付けます。 | repository の事実または capability registry を読む。 |
| `gitlab_merge_observe` | `mergeRequestIid`（正の整数） | ホストに結び付けられた GitLab MR を読み取り専用で観測する。未設定のホストは `unknown` を返す。 結び付けられた二つの MR と取り込み履歴を検証した後、ホストは同期元 ref の存在、または観測時点での不在を報告できる。不在の判定には同じ認証主体による対象 ref の完全な可視性が必要であり、削除の証明や終結権限にはならない。 |
| `work_item_get`、`work_item_outcome`、`work_item_validate` | `workItemId`（または legacy `id`）をちょうど 1 つ。`work_item_outcome` は現在の会話言語 `language`（`en`、`zh`、`zh-CN`、`ja`）と、人向け lifecycle 表示用の IANA `displayTimezone` を任意で受け付ける。 | `{"workItemId":"WI-990003-example","displayTimezone":"Asia/Tokyo"}` |
| `work_item_status` | `{"all":true}`、または Work Item id をちょうど 1 つ。 | `{"all":true}` |
| `preflight` | repository 相対の `contract` が必須。 | `{"contract":".ai/work-items/active/WI-990003-example.contract.json"}` |
| `blockers`、`safe_actions` | repository 相対の `contract` は任意。 | `{"contract":".ai/work-items/active/WI-990003-example.contract.json"}` |
| `knowledge_query` | `topic`、`component`、`state`、`workItemId` は任意。 | `{"topic":"verification"}` |
| `evidence_get` | `path`、`evidencePath`、`id` のいずれか 1 つ。 | `{"id":"WI-990003-example"}` |
| `delegated_evidence_list` | `workItemId` が必須。 | `{"workItemId":"WI-990003-example"}` |
| `work_item_controls`、`work_item_recover` | Work Item id を 1 つ、さらに object を 1 つ（それぞれ `controls`/`input`、または `receipt`/`input`）。 | `{"workItemId":"WI-990003-example","controls":{...}}` |
| `work_item_usage_record` | repository/Work Item identity、source event と label、unit、nullable token count、evidence ref/digest を含む strict な `request` object が必須です。CLI と同じ Runtime-admitted Rust service を使います。 | `{"request":{"schemaVersion":1,"repositoryId":"sha256:<digest>","workItemId":"WI-990003-example","sourceEventId":"turn-1","sourceKind":"agent-declared","role":"implementer","phase":"implementation","unit":"turn","evidenceRef":".ai/evidence/source.json","evidenceDigest":"sha256:<digest>"}}` |
| `work_item_material_review_plan` | active Work Item の read-only canonical request。`.ai` 以外の commit 済み source は clean で、raw scanner Unknown を保持します。 | `{"workItemId":"WI-990003-example"}` |
| `work_item_material_review_record` | 必須の `workItemId` と strict typed `decision`。CLI と同じ Rust service が Contract opt-in と fresh Runtime admission を再確認します。`reviewerActor` は self-declared で本人を認証せず、人/provider/release approval を与えません。Stage 1 は opt-in なしです。 | `{"workItemId":"WI-990003-example","decision":{"schemaVersion":1,"decision":"accept_permitted_unknowns","requestDigest":"sha256:<digest>","reviewerActor":"agent:Raydot","authoritySource":"user-delegation:<source>","assurance":"self_declared","evidenceRefs":[{"path":"docs/review.md","digest":"sha256:<digest>"}],"rationale":"Reviewed exact bounded syntax material.","residualRisk":"The bounded scanner remains incomplete."}}` |
| `audit_query` | 読み取り専用の exact Work Item/model/actor/event filter、Runtime `recordedAt` の inclusive `from` と exclusive `to`、1–100 件の limit、cursor、IANA `displayTimezone` を使います。不明な時刻とページ内の usage subtotal を区別します。 | `{"workItemId":"WI-990003-example","eventType":"work_item_started","limit":50,"displayTimezone":"Asia/Tokyo"}` |
| `work_item_closeout_recovery_plan`、`work_item_closeout_recover` | 両方とも `workItemId` と絶対 path の `sourceRepo` が必須。前者は読み取り専用、後者は検証済み evidence を MCP-bound destination へ書く明示操作です。 | `{"workItemId":"WI-990003-example","sourceRepo":"/absolute/path/to/source"}` |
| `verify` | `workItemId`、`command`、string 配列 `args`、有限な `timeoutSeconds`、boolean の `planOnly` は任意。command は allowlist 制。 | `{"workItemId":"WI-990003-example","command":"cargo","args":["test","--locked","--workspace"],"timeoutSeconds":600,"planOnly":true}` |
| `work_item_parallel` | `action` は `inspect`/`acquire`/`release`/`list`。前三者は id が必要で、`release` は `leaseId` も必要。 | `{"action":"inspect","workItemId":"WI-990003-example"}` |
| `work_item_amend`、`work_item_amendments` | amendment は `workItemId` と strict な typed `request` が必須です。history query は `workItemId` のみで読み取り専用です。 | `{"workItemId":"WI-990003-example","request":{...}}` |
| `work_item_environment_drift` | `action=check|record`、`workItemId`、`generation`。check は読み取り専用、record は観測 event を永続化します。 | `{"action":"check","workItemId":"WI-990003-example","generation":2}` |

人向けの結果には `work_item_outcome` を呼び、その text content を折りたたまず表示します。`--json` は自動化専用です。raw の `work_item_get` は handoff ではありません。`isError: true` は成功した空結果ではなく停止を意味します。MCP は host Agent を設定したり chat に自動投稿したり、intent、authority、acceptance、human decision を補完したりしません。結果が yellow、red、unknown、not_ready の場合、Agent/host は停止して human review を求めなければなりません。

- `verify --command <program> --args <comma-separated>` は explicit command を常に fresh に実行します。
  `--work-item <id>` は receipt を記録しますが、検出された Cargo/npm command は dynamic な
  profile-authorized path を使い、explicit custom command は常に fresh です。
- `verify --timeout-seconds <n>` は `1..=900` 秒の有限 timeout を使います。省略時は
  `cargo test --package` node の default が有限の 600 秒、それ以外の command は 300 秒です。
  明示値はすべて override であり、有限な上限を Contract または
  repository policy が認可していなければなりません。Runtime 上限超過は spawn 前に拒否されます。有効 timeout は
  plan、receipt、command digest、reuse identity に bind され、deadline 到達時は fail closed で process tree を終了します。
  `CARGO_TARGET_DIR` を明示しない場合、Cargo verification は canonical checkout path から導出した target directory を使い、
  linked worktree 間で test binary を共有しません。明示した target が優先されます。
- `verify --plan-only` は route を解決して deterministic な plan だけを出力し、project verification command は起動しません。
  Cargo workspace では metadata query を 1 回だけ行い、`cargo test --locked --workspace` を identity-bound な package node に分割します。
  formal receipt には source command、workspace member、metadata digest、exit status、bounded log、elapsed time が残ります。
- CLI と MCP の実行済み `verify` 結果には表示専用の `diagnosticSummary` が含まれ、severity、lint code、root message ごとにグループ化し、occurrence count と影響を受けた node ID を示します。要約は bounded な生の stderr byte から lossy UTF-8 で生成します。per-node result と生の output byte は `executionRecords` で変更されず、要約は永続化される strict typed verification receipt には含まれません。
- `verify --archived-recovery --work-item <id> --stage pull_request` は、レビュー済み統合変更後に archived Work Item の
  source evidence projection が stale になった場合の append-only recovery 入口です。新しい typed かつ coverage-bound な
  Runtime verification を一度だけ実行し、置き換える正確な `evidence_class_projection` judgment を記録します。Archived
  Contract、Summary、Outcome、Events、historical verification bytes は上書きしません。既に有効な recovery または矛盾した
  candidate がある場合は project command の起動前に停止します。Archived Contract 自体が変わった場合はこの入口ではなく
  `work-item revalidate-archived` を使用します。
- `work-item recover-selected-successor-lineage --repo <path> --id <root> --input <receipt.json>` は、すでに選択された複数段 successor lineage のための append-only close recovery path です。receipt は隣接する predecessor/successor edge をすべて列挙し、各 node の archived Contract、Summary、Outcome、Events、verification、archive manifest、close、finalization head、provider PR identity、明示的な human decision を正確な bytes と current Runtime に bind しなければなりません。successor を作成せず、歴史 record も書き換えません。missing、malformed、foreign、stale、digest mismatch、fork、ambiguous な lineage は fail-closed です。有効な receipt は対象に含まれる archived node の pending-close projection だけを解消します。
- `--command` なしの `verify` は Cargo または npm を検出し、confirmed profile で cross-process reuse できます。
  現在の repository、snapshot、profile、Runtime、command、scope、stage、runner、base、toolchain、dependency、policy
  identity がすべて exact match の場合だけ reuse を許可します。それ以外は宣言された command を実行し、拒否/昇格理由を返します。
  timing や cache state が required/protected node を省略することはありません。
- `verify --workers <n>` は positive worker count を要求し、既定値は 1 です。Work Item に bind された `verify` は既定で serial です。Runtime が node ごとの dependency readiness と isolated output を検証できるまでは、明示的な `--workers >1` は fail closed になります。同じ immutable route/source identity を使い、相互依存がなく、output を分離し、resource limit 内に収まる independent CI job は並列実行できます。Receipt の producer-consumer は順序を維持します。
- `work-item boundary --repo <path> --id <id> --file <boundary.json>` は optional な
  `concurrencyBoundary` を Contract に bind します。4 種類の path と `maxWorkers` を検証しますが、
  `maxWorkers` は slot 容量であり `verify --workers` とは別です。
- `work-item slot acquire|release|list` は `.ai/parallel/leases/` の exclusive lease を管理します。
  lease は repository と Work Item に bind され、欠落・壊れた boundary、曖昧な path、stale state は fail closed
  になります。global な current Work Item は作りません。
- `start` は `--id`、`--intent`、`--goal` が必須です。green governed flow には `--authority authorized` が必要です。
- `start` または `work-item new` の前に Runtime は repository-scoped entry gate を評価します。`.ai` 以外の作業ツリー変更、detached HEAD、検出された remote default ref と現在の HEAD の不一致、または有効な close decision のない archived Work Item があれば fail closed になります。gate は archived bytes を書き換えません。`work-item recover` の successor は明示的な同じ recovery chain の継続であり、独立した次の Work Item ではありません。その preflight は archived scope の関係も評価します。valid で明確に disjoint な歴史 scope は全体 blocker にせず、overlap は同じ repository に bind された recovery decision の場合だけ許可し、malformed、foreign、stale、symlink、digest mismatch の歴史は fail-closed のままです。
- 同じ entry gate は、通常の Work Item が repository の primary worktree または既知の default branch を使うことも拒否します。feature branch の専用 linked worktree を使用してください。明確な remote default base のない linked worktree は ready とせず拒否します。linked worktree がない local calibration repository は、base が検出可能になるまで `status: unknown` のままです。
- `work-item new --repo <path> --id <id> --mode <mode>` は `not_ready` skeleton を作ります。snapshot-derived facts だけを埋め、
  human field は空または `unknown` のままです。移行期の `start` も同じ writer を使います。repository-local の
  exclusive reservation により重複競合は fail closed になり、同じ ID では 1 件だけが成功し、異なる repository は独立して動作します。
- `start` が skeleton を activate するとき、既知の repository fact から Cargo の既定 verification command を選びます。
  `Cargo.lock` がある repository は `cargo test --locked --workspace`、lockfile がない Cargo repository は
  `cargo test --workspace` を使います。非 Cargo repository には Cargo command を推測せず、owner-approved check の宣言が必要です。
  この選択は deterministic であり、人間が所有する intent や acceptance の代替ではありません。
- `work-item outcome --repo <path> --id <id>` は完了内容、問題、停止、リスク、不明点、判断、検証、影響、次の action の順で人間向け結果を表示します。
  automation には `--json` を使います。status marker と言語規則は[人間向け Outcome](outcome-report.ja.md)を参照してください。
  Work Item の完了時には型付きの `*.task-report.json`、人間向けの `*.task-report.md`、append-only の `*.events.jsonl` も bind されます。
  これらは evidence-bound projection であり、追加の authority でも Contract/verification receipt の代替でもありません。
- `work-item outcome --display-timezone Asia/Tokyo` は人向けの結果に IANA タイムゾーンを
  明示した lifecycle 時刻を追加します。表示値には各イベントの recordedAt を使います。
  開始、完了、アーカイブ、終了の UTC evidence は別々に保持し、未到達の終端と信頼できない壁時計の
  経過時間は不明のままです。壁時計の経過時間には待機が含まれ、プロセスの `elapsedMs` は単調時計を使います。
  既定の出力と immutable な `--delivery` bytes は変えません。
- `work-item finalize-recovery --repo <path> --id <id> --input <receipt.json>` は immutable な旧
  finalization receipt に対する append-only の Runtime-bound 歴史分類を記録します。入力には正確な
  predecessor digest、repository/Work Item/Contract base、current Runtime、actor、authority、reason、
  timestamp の binding が必要です。旧 primary worktree は `historicalKind=shared_worktree_retained`、
  PR のない歴史的 merge は完全な `historicalKind=direct_merge_no_pr` finalization receipt を使います。
  canonical predecessor が存在しない場合、このコマンドは direct-merge receipt を最初の canonical
  record として受け付け、`finalize` と同じ archive、Contract、Git parents、repository、current Runtime
  検証を適用します。recovery 分類を作成せず、歴史 bytes も書き換えません。同じ primary worktree と
  repository/base facts に束縛された場合だけ provisional legacy Contract context を解決できます。
  その他の mismatch は fail-closed となり、`resourceContext.worktree` や
  `resourceContext.baseRevision` など binding category を示します。predecessor は書き換えられず、
  direct-merge receipt は archived Contract の元の local `resourceContext` をそのまま保持することも
  できます。Runtime はこれを歴史的な宣言として扱いますが、receipt の branch、worktree、base、実際の
  merge parents、repository identity、`historical_low` assurance は引き続き厳密に bind されます。
  plan は明示的な historical provider/URL を使う identity-consistent な `resourceContext` も出力するため、
  Agent が形式を推測する必要はありません。predecessor は書き換えられず、
  recovery record だけで Work Item が green になることもありません。
- `work-item finalize-recovery-plan --repo <path> --id <id>` は read-only の歴史 recovery discovery
  boundary です。immutable predecessor の path/digest、producer Runtime identity、shared-primary
  の disposition、未入力の human fields を返します。canonical predecessor がない場合は実際の
  `--merge-commit <sha>` を渡すと parents を検証し、repositoryId、current Runtime、merge commit、
  parents、base revision、zero-PR URL など決定的な identity facts と、`pullRequest.number=0`、
  `historical://direct-merge/<sha>` を含む完全な型付き receipt skeleton を出力します。
  `pullRequest.baseRevision` は実際の merge 第一 parent、`historical.contractBaseRevision` は
  archived Contract base であり、どちらも保持する決定論的な事実です。archived Contract の
  digest/base と provisional context も示します。archived Contract に non-provisional な resource
  context がある場合、plan は receipt/operation ID、branch/worktree identity、base branch/remote、
  merged の before/after PR state、および `historical_resource_state_unknown` を含む保守的な
  `retained` result も埋めます。Agent が protocol field を再構成する必要はありません。人間が入力する
  のは `actor`、`authoritySource`、`reason`、`timestamp` だけです。context が不完全な場合は
  `humanInputRequired` に明示します。`.ai/decisions` は変更せず、PR number・authority・human decision を
  捏造しません。
- 最初の direct merge record では、出力された `suggestedReceipt` が完全な protocol input です。
  `humanInputRequired` に列挙された項目だけを追加し、`work-item finalize-recovery`（明示的な歴史入口）または
  `work-item finalize`（通常の記録入口）へそのまま渡します。両方の入口は同じ identity-bound bytes を受け付けなければ
  なりません。Runtime 自身の plan 出力を拒否した場合は、失敗入力を `.ai/` の外に保持して Runtime defect として報告し、
  receipt の再構成や PR の捏造をしないでください。
- `migrate plan --repo <path>` は schema が compatible でも `historicalFinalization` を追加で
  報告します。有効な close binding を持つ旧 receipt は `historical_verified`/
  `historical_low`、pending または読めない receipt は `recovery_required`/`invalid` と safe
  action を示します。歴史 discovery は schema migration と分離され、predecessor bytes を書き換えません。
- `finish`、`archive`、`close` は stdout の lifecycle JSON を変更せず、既定では同じ
  検証済み Human Outcome を stderr に render します。機械専用出力には `--json` を
  指定します。`finish` が block された場合、CLI は永続化済みの赤または黄の Outcome
  を先に表示し、元の nonzero error を返します。failed gate を成功に変換しません。
  CLI は埋め込み先の Agent/UI に会話 panel の表示や展開を強制できません。host は
  stderr handoff を表示するか、`work-item outcome` で決定的に再生する必要があります。
- `archive` と `archive-historical` は常に完全な Outcome を準備します。
  `AI_COCKPIT_OUTCOME_HOST_PROGRAM` が host adapter executable を指定すると、各 segment を
  JSON `assistant_message` request として送り、adapter は実際の message 単位 receipt を返す
  必要があります。未設定の場合は `full_handoff_only` と host の受理・表示 unknown を明示します。
  送信が中断した後は `work-item outcome --delivery` で同じ archive delivery を ID に束縛された
  progress record から再試行でき、archive や verification は再実行しません。
- `work-item status --repo <path> --id <id>` は read-only で lifecycle、governance、activity health、fact count、blocker、unknown、evidence、source digest を返します。scheduler を動かさず、割合を発明しません。
- `work-item inspect --repo <path> --id <id>` は compatibility、implementation approach、parallel slot の read-only projection です。
  approach はメモリ上で計算され、`.ai/work-items/active/<id>.approach.json` は作成・更新されません。
  repository-local の approach artifact が必要な場合は、明示的な write boundary である
  `work-item approach` を使用します。
- 有効な close decision がない archived Work Item は lifecycle blocker であり、完了ではありません。`safeActions` は残りの handoff を明示します。resource-bound item では `finalize_resources` または `cleanup_resources`、`record_finalization`、`finalize_verify`、続いて `close_after_cleanup`（Deleted receipt の検証済みなら `close`）が必要です。外部 resource がない item では `close_after_review` が必要です。Agent はこれらの action に従い、predecessor が close または明示的 recovery されるまで次の Work Item を開始してはいけません。
- top-level `status` には deterministic な `readiness` object も含まれます。名前付きで clean な branch が唯一検出された remote default revision と一致し、active Work Item がなく、close 待ちの archived Work Item もない場合だけ `readyOnBase: true` になります。remote metadata が欠落または曖昧な場合は `state: unknown` であり、green にはなりません。`blocked` は entry blocker を、`unclosedArchivedWorkItems` は close または明示的 recovery が必要な記録を示します。
- `work-item status --repo <path> --all --json` は active/archived Work Item を stable な ID 順で集約し、
  固定の green/yellow/red/unknown count、member diagnostic/digest、current repository snapshot digest、
  deterministic な index digest を返します。malformed または foreign な member は explicit unknown entry
  となり、他の member は可視のままです。この dynamic counterpart は
  `.ai/cockpit/work-items/index.json` や item ごとの status file を書きません。MCP では
  `work_item_status` に `{"all": true}` を渡します。
- `capability show --repo <path>` は Runtime identity と repository に bind した registry を返します。
  observed technical capability、profile confirmation、repository binding、adopter acceptance、external ownership
  は別 state です。file の存在だけでは `adopter_accepted` を証明せず、missing、malformed、stale、foreign
  input は unknown のままです。MCP では `capability_show` を使います。
- Outcome 試行の読み取り専用インターフェース事実は、`capability show` に
  `--surface work-item-outcome` を追加して取得できます。以下の生成領域は Runtime の protocol projection
  から出力され、解析と wire shape だけを表し、権限や lifecycle の readiness を与えません。

`cargo run --locked --offline -p cockpit-cli --bin cockpit-interface-references -- --repo <path> --write` で
マークされた領域だけを更新できます。ドキュメント gate は副作用のない
`--check` モードを使います。

<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN work-item-outcome -->
### インターフェース事実: `work-item-outcome`

- Schema: `v1`
- Runtime: `2.0.0`
- パラメータ名、型、必須性、既定値、列挙値は構造化された事実であり、この説明は権限を与えません。

#### `cli` · トランスポート: `argv`

| パラメータ | 型 | 必須 | 既定値 | 列挙 | 別名 |
| --- | --- | --- | --- | --- | --- |
| `id` | `string` | `yes` | `—` | `—` | `—` |
| `delivery` | `boolean` | `no` | `false` | `—` | `—` |
| `json` | `boolean` | `no` | `false` | `—` | `—` |
| `view` | `enum` | `no` | `summary` | `summary | full` | `—` |
| `language` | `enum` | `no` | `—` | `en | zh | zh-CN | ja` | `—` |
| `display-timezone` | `string` | `no` | `—` | `—` | `—` |

#### `mcp` · トランスポート: `json-rpc`

| パラメータ | 型 | 必須 | 既定値 | 列挙 | 別名 |
| --- | --- | --- | --- | --- | --- |
| `workItemId` | `string` | `yes` | `—` | `—` | `id` |
| `language` | `enum` | `no` | `—` | `en | zh | zh-CN | ja` | `—` |
| `view` | `enum` | `no` | `summary` | `summary | full` | `—` |
| `displayTimezone` | `string` | `no` | `—` | `—` | `—` |
| `delivery` | `boolean` | `no` | `false` | `—` | `—` |
| `deliveryProgress` | `object` | `no` | `—` | `—` | `—` |

<!-- AI_COCKPIT_INTERFACE_FACTS:END work-item-outcome -->

<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN work-item-usage-record -->
### インターフェース事実: `work-item-usage-record`

- Schema: `v1`
- Runtime: `2.0.0`
- パラメータ名、型、必須性、既定値、列挙値は構造化された事実であり、この説明は権限を与えません。

#### `cli` · トランスポート: `argv`

| パラメータ | 型 | 必須 | 既定値 | 列挙 | 別名 |
| --- | --- | --- | --- | --- | --- |
| `repo` | `string` | `yes` | `—` | `—` | `—` |
| `input` | `string` | `yes` | `—` | `—` | `—` |

#### `mcp` · トランスポート: `json-rpc`

| パラメータ | 型 | 必須 | 既定値 | 列挙 | 別名 |
| --- | --- | --- | --- | --- | --- |
| `request` | `object` | `yes` | `—` | `—` | `—` |

<!-- AI_COCKPIT_INTERFACE_FACTS:END work-item-usage-record -->

<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN work-item-usage-import -->
### インターフェース事実: `work-item-usage-import`

- Schema: `v1`
- Runtime: `2.0.0`
- パラメータ名、型、必須性、既定値、列挙値は構造化された事実であり、この説明は権限を与えません。

#### `cli` · トランスポート: `argv`

| パラメータ | 型 | 必須 | 既定値 | 列挙 | 別名 |
| --- | --- | --- | --- | --- | --- |
| `repo` | `string` | `yes` | `—` | `—` | `—` |
| `input` | `string` | `yes` | `—` | `—` | `—` |

#### `mcp` · トランスポート: `json-rpc`

| パラメータ | 型 | 必須 | 既定値 | 列挙 | 別名 |
| --- | --- | --- | --- | --- | --- |
| `request` | `object` | `yes` | `—` | `—` | `—` |

<!-- AI_COCKPIT_INTERFACE_FACTS:END work-item-usage-import -->

<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN work-item-material-review-plan -->
### インターフェース事実: `work-item-material-review-plan`

- Schema: `v1`
- Runtime: `2.0.0`
- パラメータ名、型、必須性、既定値、列挙値は構造化された事実であり、この説明は権限を与えません。

#### `cli` · トランスポート: `argv`

| パラメータ | 型 | 必須 | 既定値 | 列挙 | 別名 |
| --- | --- | --- | --- | --- | --- |
| `repo` | `string` | `yes` | `—` | `—` | `—` |
| `id` | `string` | `yes` | `—` | `—` | `—` |

#### `mcp` · トランスポート: `json-rpc`

| パラメータ | 型 | 必須 | 既定値 | 列挙 | 別名 |
| --- | --- | --- | --- | --- | --- |
| `workItemId` | `string` | `yes` | `—` | `—` | `—` |

<!-- AI_COCKPIT_INTERFACE_FACTS:END work-item-material-review-plan -->

<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN work-item-material-review-record -->
### インターフェース事実: `work-item-material-review-record`

- Schema: `v1`
- Runtime: `2.0.0`
- パラメータ名、型、必須性、既定値、列挙値は構造化された事実であり、この説明は権限を与えません。

#### `cli` · トランスポート: `argv`

| パラメータ | 型 | 必須 | 既定値 | 列挙 | 別名 |
| --- | --- | --- | --- | --- | --- |
| `repo` | `string` | `yes` | `—` | `—` | `—` |
| `id` | `string` | `yes` | `—` | `—` | `—` |
| `input` | `string` | `yes` | `—` | `—` | `—` |

#### `mcp` · トランスポート: `json-rpc`

| パラメータ | 型 | 必須 | 既定値 | 列挙 | 別名 |
| --- | --- | --- | --- | --- | --- |
| `workItemId` | `string` | `yes` | `—` | `—` | `—` |
| `decision` | `object` | `yes` | `—` | `—` | `—` |

<!-- AI_COCKPIT_INTERFACE_FACTS:END work-item-material-review-record -->

<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN audit-query -->
### インターフェース事実: `audit-query`

- Schema: `v1`
- Runtime: `2.0.0`
- パラメータ名、型、必須性、既定値、列挙値は構造化された事実であり、この説明は権限を与えません。

#### `cli` · トランスポート: `argv`

| パラメータ | 型 | 必須 | 既定値 | 列挙 | 別名 |
| --- | --- | --- | --- | --- | --- |
| `repo` | `string` | `yes` | `—` | `—` | `—` |
| `work-item-id` | `string` | `no` | `—` | `—` | `—` |
| `from` | `string` | `no` | `—` | `—` | `—` |
| `to` | `string` | `no` | `—` | `—` | `—` |
| `reported-model` | `string` | `no` | `—` | `—` | `—` |
| `actor` | `string` | `no` | `—` | `—` | `—` |
| `event-type` | `string` | `no` | `—` | `—` | `—` |
| `limit` | `integer` | `no` | `—` | `—` | `—` |
| `cursor` | `string` | `no` | `—` | `—` | `—` |
| `display-timezone` | `string` | `no` | `—` | `—` | `—` |

#### `mcp` · トランスポート: `json-rpc`

| パラメータ | 型 | 必須 | 既定値 | 列挙 | 別名 |
| --- | --- | --- | --- | --- | --- |
| `workItemId` | `string` | `no` | `—` | `—` | `—` |
| `from` | `string` | `no` | `—` | `—` | `—` |
| `to` | `string` | `no` | `—` | `—` | `—` |
| `reportedModel` | `string` | `no` | `—` | `—` | `—` |
| `actor` | `string` | `no` | `—` | `—` | `—` |
| `eventType` | `string` | `no` | `—` | `—` | `—` |
| `limit` | `integer` | `no` | `50` | `—` | `—` |
| `cursor` | `string` | `no` | `—` | `—` | `—` |
| `displayTimezone` | `string` | `no` | `—` | `—` | `—` |

<!-- AI_COCKPIT_INTERFACE_FACTS:END audit-query -->

<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN audit-export -->
### インターフェース事実: `audit-export`

- Schema: `v1`
- Runtime: `2.0.0`
- パラメータ名、型、必須性、既定値、列挙値は構造化された事実であり、この説明は権限を与えません。

#### `cli` · トランスポート: `argv`

| パラメータ | 型 | 必須 | 既定値 | 列挙 | 別名 |
| --- | --- | --- | --- | --- | --- |
| `repo` | `string` | `yes` | `—` | `—` | `—` |
| `work-item-id` | `string` | `no` | `—` | `—` | `—` |
| `from` | `string` | `no` | `—` | `—` | `—` |
| `to` | `string` | `no` | `—` | `—` | `—` |
| `reported-model` | `string` | `no` | `—` | `—` | `—` |
| `actor` | `string` | `no` | `—` | `—` | `—` |
| `event-type` | `string` | `no` | `—` | `—` | `—` |
| `limit` | `integer` | `no` | `—` | `—` | `—` |
| `cursor` | `string` | `no` | `—` | `—` | `—` |
| `display-timezone` | `string` | `no` | `—` | `—` | `—` |
| `output` | `string` | `no` | `—` | `—` | `—` |

<!-- AI_COCKPIT_INTERFACE_FACTS:END audit-export -->

<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN evidence-bundle-plan -->
### インターフェース事実: `evidence-bundle-plan`

- Schema: `v1`
- Runtime: `2.0.0`
- パラメータ名、型、必須性、既定値、列挙値は構造化された事実であり、この説明は権限を与えません。

#### `cli` · トランスポート: `argv`

| パラメータ | 型 | 必須 | 既定値 | 列挙 | 別名 |
| --- | --- | --- | --- | --- | --- |
| `repo` | `string` | `yes` | `—` | `—` | `—` |
| `input` | `string` | `yes` | `—` | `—` | `—` |
| `work-item` | `string` | `no` | `—` | `—` | `—` |

#### `mcp` · トランスポート: `json-rpc`

| パラメータ | 型 | 必須 | 既定値 | 列挙 | 別名 |
| --- | --- | --- | --- | --- | --- |
| `input` | `string` | `yes` | `—` | `—` | `—` |
| `workItemId` | `string` | `no` | `—` | `—` | `—` |
| `taskCaller` | `object` | `no` | `—` | `—` | `—` |

<!-- AI_COCKPIT_INTERFACE_FACTS:END evidence-bundle-plan -->

- `observe`、`capability show`、top-level `status`、single/all Work Item status を繰り返しても、tracked
  repository bytes や observer cache は書きません。
- `work-item validate --repo <path> --id <id> [--json]` は Contract/Summary の scenario coverage、stable acceptance evidence、intent alignment、任意の final-dimensions receipt を read-only で検証します。
  `work-item controls --repo <path> --id <id> --input <json>` は明示された projection field（`evidenceClasses` と identity-bound な `decisionEvidence` review receipt を含む）だけを記録し、lifecycle state、Contract fact、verification receipt は変更しません。
  `evidenceClasses` は Contract の各 non-built-in evidence class を明示的に対応付けます。各項目は current Contract digest、regular かつ symlink でない repository file、locator、`passed` 状態、file SHA-256 に bind されなければなりません。欠落、変更、malformed、foreign な evidence は reject または stale となり、scenario を verified にしただけでは custom evidence class を満たしません。
  `governanceProfile.evidenceClassStages` に `{"schemaVersion":1,"classes":[{"class":"adopter","requiredFrom":"finish"}]}` を明示すると、列挙した宣言済み custom class だけを延期できます。`requiredFrom:"verification"` と未列挙の class は実行前提のままです。typed amendment は保護された `evidence-class-stages` capability を追加するため、旧 Runtime はこの Contract を拒否しなければなりません。`implementation_active` または `checkpointed` の場合だけ、未取得の finish-only member を `evidenceClasses` から省略します。空の evidence や `unverified` placeholder は入力しません。入力済み member には従来の identity、file、digest、passed の検査がすべて適用されます。unknown state、terminal marker、`finish_ready`、finish/archive/close は完全な evidence を要求し続けます。未検証 scenario はそのまま表示され、この宣言や source verification により passed にはなりません。
  `record_governance_controls` は active Work Item に対する Runtime-admitted write action です。verification 済みでも必須 control の evidence が不足している場合、status は `finish` を許可せず不足 evidence の記録を推奨します。記録後に status を再取得して次の action を確認します。
- `work-item recover --repo <path> --id <id> --input <receipt.json>` は identity-bound な `retry`、`successor`、または `supersede` decision を記録します。`supersede` には bind 済みの successor Work Item が必要で、predecessor を明示的な履歴 `superseded` 状態へ archive します。元の bytes は書き換えません。receipt は predecessor の Contract、Summary、Outcome、存在する場合は event digest と current Runtime identity に bind されなければなりません。既存 receipt は上書きせず、後続 decision は digest suffix ファイルに append されます。recovery receipt だけで verification を green にしたり predecessor を書き換えたりすることはありません。superseded predecessor は現在の成功・失敗ではなく、後続処理は successor が担います。Outcome/archive consumer は current candidate ごとに regular-file/filename 境界、repository/current Runtime identity、predecessor digest、timestamp、decision shape、successor Contract binding を再検証します。invalid または ambiguous な candidate は `recovery_decision_invalid` として fail closed になり、historical archive bytes と projection は immutable のままです。新しい archive の Contract/Summary/Outcome/Events と predecessor digest が一致しなくなった retry は消費済みの履歴として扱い、static gate は recovered の終端状態を作らず実際の finalization path を投影します。一致する blocked retry は引き続き fail closed の recovery です。
- `work-item reopen --repo <path> --id <id> --input <decision.json>` は、default branch に未到達で provider Release が存在しない archive 済み Work Item を修正可能な `checkpointed` 状態へ戻し、監査可能な `retry` recovery を適用します。人間の decision は archive manifest digest、失敗証跡（https URL またはリポジトリ内ファイル）、`releaseTag`。Runtime 自身が読み取り専用の `gh api` で GitHub の実際の default branch とその commit（ローカルの `origin/<default>` と一致が必要）、その tag の Release（HTTP 404 のみ不存在）、リモート tag を照会します。tag はローカルと GitHub の両方でこの Work Item の finish commit を指す必要があります。ネットワーク・権限などの照会失敗は不明として停止します、actor、authority、reason、resume condition、実行中 Runtime に bind されます。archive の bytes は `.ai/work-items/archive-history/<id>/<sequence>/` へそのままコピーされ上書きされず、`.ai/decisions/<id>.reopen.<digest>.json` receipt が追加されます。close、retire、finalize、supersede 済み、または default branch にマージ済みの archive は拒否され、tag には触れず、既存の verification は再実行まで stale のままです。 トリガー `required_runtime_repair` は、未公開の候補を出す前に修復が必要な新しい要件や Runtime の欠陥のためのものです。`.ai/evidence/<id>` 配下のリポジトリ内の証跡ファイル（80 バイト以上）に要件とその出所を書く必要があり、URL だけは拒否され、委任は決してこれを対象にしません。
- `work-item reopen-delegate --repo <path> --id <id> --input <delegation.json>` は、人間による委任を 1 件記録します（actor、authority、reason、decidedAt、`releaseTag`、`triggers: [hosted_ci_failure]`、`maxReopens` 1-5、14 日以内の `expiresAt`）。保存先は不変の `<id>.reopen-delegation.<digest>.json` です。scope の amend、tag、Release、権限の変更は決して対象になりません。続けて `work-item reopen --repo <path> --id <id> --delegated` を使うと、手書きのファイルなしで委任の下で決定します。Runtime は、有効で期限内かつ回数が残っている委任がちょうど 1 件あること、HEAD の commit に対する hosted CI の実行がすべて完了し少なくとも 1 件が失敗していること（回答が無い・不明・進行中・成功のみの場合は停止）、archive が HEAD にコミット済みであること、人間の決定と同じ GitHub の観測を要求します。receipt には actor `runtime:delegated-reopen`、委任のパスと digest、人間の委任者、失敗した CI のアドレスが記録されます。有効な委任が無い場合は、従来どおり人間の決定が必要です。
- `work-item scope-review --repo <path> --id <id>` は、常設の委任の下で、通常の追加のみの scope amend に対する計画レビューを記録します。手書きのファイルは不要です。委任（`work-item reopen-delegate`）には `scopeReview` の付与を含められます: `allowedScopePatterns`（1-20 個。`**`、`.ai/**`、`.github/**`、安全でないパスは不可）、`maxPathsPerAmendment`（1-20）、`maxReviews`（1-10）。この場合 `triggers` は空にできます。Runtime がレビューするのは、すべての変更が付与パターン内の具体的なパスの追加だけである amend（Runtime 自身が追加する capability 宣言を除く）で、preflight が最新かつ赤でなく、回数が残っている場合です。それ以外のフィールド、glob、付与範囲外のパス、out-of-scope との重なりは人間が扱います。レビューは、由来 `runtime:delegated-scope-review`、委任のパスと digest、人間の委任者とともに記録され、計画のレビューであって、チェックが通った証拠ではありません。
- `work-item revalidate-archived --repo <path> --id <predecessor> --successor <id> --reason <text> --actor <id> --authority-source <source> --resume-condition <text> [--evidence-ref <ref>] [--policy-ref <ref>]` は、archive 後に reviewed Contract が修正された場合の first-class append-only revalidation path です。現在の archive manifest を検証し、historical verification evidence を保持して digest-bind し、predecessor が pending close の間に `not_ready` successor を作成します。successor は自分の start、verification、archive、finalization、明示的な close を完了し、その後に predecessor を close できます。この command は predecessor の Contract、archive、Outcome、Events、verification evidence を書き換えません。malformed、foreign、stale、contradictory な履歴は fail-closed です。
- predecessor に旧 Runtime の有効な provider PR finalization receipt がある場合、terminal な Contract-amendment successor が cross-version close の正式経路になります。successor の current verification、finalization、human close が bind された後、predecessor `close` は `historicalRevalidation` と `assurance=historical_low` を記録し、旧 receipt の正確な path、digest、sequence を bind します。旧 receipt bytes と provider/PR identity は immutable のまま保持され、`direct_merge_no_pr` へ再分類されません。successor が未解決、または archive、Contract、evidence、receipt、lineage の binding が malformed、foreign、stale、contradictory の場合は、現在 Runtime の identity 検証が引き続き fail-closed になります。
- `profile propose --repo <path>` は read-only の `candidate`/`proposed` amendment を出力し、profile baseline を適用しません。
- `agent list --repo <path>` は read-only です。`agent install` だけが通常の adapter write entry point で、
  `--provider` が必要です（`auto` は安全な surface が 1 つだけの場合に限り、`AGENTS.md` では Codex を選びます）。`agent doctor --repo <path> --json`
  は strict state report を返し、0（verified）、1（degraded）、2（configuration error）、3（human intervention）の exit code を使います。
  managed section または ownership record が変更されていれば `repair` と `detach` は fail closed し、global Agent/MCP config は変更しません。
- `preflight --contract` は通常 `start` が作る `.ai/work-items/active/<id>.contract.json` を指します。
- `inspect`、`status`、`doctor`、`work-item outcome` は read-only query です。`preflight` は明示的な governance write entry で、評価結果/projection を永続化し、実際に変更した path を `changedPaths` で返します。同じ入力で書き込みがなければ空配列です。verification や repair は実行しません。
- `work-item new` は `not_ready` の skeleton を作ります。これを `preflight` すると意図的に
  `yellow` と `reviewState: needs_human_confirmation` になり、人の項目を埋めてから再度 preflight して checkpoint します。
- `close --human-decision approved|confirmed|rejected` は human decision record であり verification evidence ではありません。
  Runtime が受け付ける canonical token は `approved`、`confirmed`、`rejected`、
  `superseded`、`superseded_failed_delivery` だけです。自由な説明は `--reason` に
  記録します。`approved` と明示的な `confirmed` は正の terminal choice ですが、
  `rejected` は Work Item を Implemented に昇格させず、二つの `superseded` token は
  明示された履歴または abandoned-delivery の close path に限ります。
- `evidence import --repo <path> --work-item <id> --metadata <metadata.json>
  --raw <provider-output>` は strict な `DelegatedEvidence` metadata を exact raw-byte
  digest と照合し、`.ai/evidence/external/` に repository/Work Item-bound receipt を書きます。
  `evidence list` は receipt を再検証し、expired/revoked provider claim を authority に変えません。
- `evidence policy --repo <path> --work-item <id> --classification <value>
  --persistence <value> --retention-days <n>|--expires-at <timestamp>
  --disposal-action <action>` は strict な retention policy を bind します。
  `secret_prohibited` は `full_capture` と `redacted_capture` を拒否し、
  `digest_only` は command の raw output を保存せず、`no_persistence` は completion
  evidence を保存できない場合に fail closed します。`evidence purge-plan --repo <path>`
  は決定論的な plan だけを出力し、自動削除はしません。
- `audit export --repo <path> [--output <file>]` は event ID、subject digest、repository/Work Item identity、
  Runtime identity を含む安定した `AuditEvent` を出力します。manifest は
  `externalRetentionRequired: true` を設定し、output file は idempotent です。これは SIEM、WORM、
  S3 Object Lock など外部 retention owner への handoff に限られます。
- `audit query --repo <path> [--work-item-id <id>] [--from <RFC3339>] [--to <RFC3339>]
  [--reported-model <model>] [--actor <actor>] [--event-type <type>]
  [--limit <1..100>] [--cursor <cursor>] [--display-timezone <IANA>]` は読み取り専用の typed page を返します。
  時間範囲は Runtime `recordedAt` のみに適用し、別の時刻から補完しません。source が変わると cursor は `stale_cursor` を返します。
  `capability show --surface audit-query` で CLI/MCP parameter を確認できます。
- `audit export` に query filter を指定すると同じ page 形式を使い、filter のない呼び出しは schema-v1 manifest を維持します。
  明示的な `--output` は legacy の同一バイト、または filtered export の同じ source snapshot と page を受け入れます。既存ファイルは書き換えず、異なる結果は拒否します。
  `capability show --surface audit-export` で CLI parameter を確認できます。
- `audit cognitive-benefit --repo <path> [--binary <path>] [--check]` は固定の 7 ケース評価を Rust で実行します。
  `--check` は評価 artifact を書き換えません。指定しない場合は選択した repository の `.ai/evidence/` に JSON、
  `.ai/evidence/external/` に Markdown を書きます。明示的な `--binary` は存在する実行可能ファイルを指す必要があり、
  無効な指定は失敗し、別の Runtime への fallback、暗黙の Cargo build、評価 artifact の書き込みはしません。
  存在しないファイルと Unix で実行権限のないファイルは評価前に拒否されます。それ以外の起動失敗は選択したファイルの実行時に報告されます。
  これは従来の Python evaluator の fallback との意図的な安全上の差分です。有効な明示的 binary の出力 parity は維持します。
  Python は parity test の oracle として残しますが repository gate には使用しません。参加者調査や認知上の利益を測定済みとは主張しません。
- Task Outcome report は strict typed JSON projection です。各 claim は可能な場合 evidence reference を持ち、明示的な inference は verified fact ではありません。
  event stream は Work Item finish ごとに append-only で、repository/Work Item identity、順序、安全な detail、evidence reference の境界を検証します。
  archive manifest は event stream と report JSON/Markdown digest を bind し、close receipt は final report と digest を含みます。
- 監査可能な decision には `--actor`、`--authority-source`、`--reason`、`--decided-at` と、任意の
  `--evidence-ref`、`--policy-ref`、`--resume-condition` を指定します。結果の `structuredDecision` は
  `.ai/decisions/<id>.close.json` に保存されます。legacy flag も明示的なまま、`legacy-cli` provenance を付けて記録します。
- `compatibility --repo <path>` は installed Runtime と attached repository schema の
  `COMPATIBLE`、`MIGRATION_REQUIRED`、`INCOMPATIBLE` を返します。`migrate plan` は read-only です。
  `migrate apply` は `--approved` がなければ書き込まず、Work Item、evidence、decision、knowledge、
  archive history を書き換えません。
- attached protocol file が揃った後の stateful governance command は `COMPATIBLE` を要求します。
  `MIGRATION_REQUIRED` と `INCOMPATIBLE` は、新しい Work Item、lifecycle record、verification evidence、
  profile/adapter write、governed MCP operation を作成する前に fail closed します。migration review 用の
  read-only diagnostic は引き続き利用できます。

## Verification 前の projection と failure recovery

repository が三言語の reference-parity convention を宣言している場合、`preflight` と
`checkpoint` の前に、新しい Work Item の regular かつ symlink でない三つの page を
`docs/work-items/` に作成し、三つの `docs/reference/reference-parity*` ledger にそれぞれ正確に一行を
登録します。各 prearchive page は `status: in_progress`、一致する `workItemId`、`lastVerifiedBy` を持ち、
terminal field は close 後の promotion だけが書きます。Runtime は `preflight`、project verification process
を開始する直前、close decision を書く直前にこの条件を検査します。page または row が欠落・malformed の
場合は正確な path と理由を出し、高コストな process を開始しません。この convention がない repository は
generic lifecycle のままです。

失敗したという事実だけでは successor を作成できません。同じ root cause が現在の Contract の scope、
authority、base 内にある限り、attempt を保存し、現在の Work Item を修正します。Contract を amend/revalidate
してから、binding された `retry` を使います。scope、authority、base が本当に異なる場合、独立した変更、
安全な in-scope 修正が不可能な場合、immutable failed delivery の再 delivery、または人の明示的な指示がある
場合だけ successor を作成します。分類が不明なら停止して人の判断を求め、lifecycle cost を避けるためだけに
新しい Work Item を作成しません。successor は predecessor binding を持つ `work-item recover` で作成し、
bare `start` で関係を後付けしません。

## Close 後の documentation promotion

structured `close` の後に実行します。

```text
cargo run --locked --offline -p cockpit-repository --bin cockpit-promotion-evidence-input -- <repo> <id> --promote
cargo run --locked --offline -p cockpit-repository --bin cockpit-promotion-evidence-input -- <repo> --check-all
```

最初の command は exact regular archive Contract と raw digest、passing verification
receipt、unique linear finalization chain、sequence-2 `deleted` head、merged provider
identity、approved close bindings を検証してから controlled documentation fields を
更新します。write target は `status`、`lastVerifiedBy`、4 個の `terminal*`
frontmatter fields、exact tri-language parity rows だけです。2 番目は mandatory
quality/terminal-CI form であり、write しません。missing、foreign、ambiguous、
malformed、symlinked、mismatched、stale input は fail closed です。これらの repository
helper commands は Runtime Core が documentation を自動編集することを意味しません。

## Contract/Summary control validation

repository library は Agent/MCP adapter 向けに
`validate_work_item_governance_controls` を提供します。scenario coverage、
acceptance evidence、intent alignment、任意の final-dimensions receipt を
一つの stable report として read-only で検証します。欠落項目を埋めず、
`blocked` または `unknown` として返します。final receipt は参照源と同じ
20 dimensions を使用し、`fourPillarProjection` は明示された任意の表示用
projection です。`4D` は protocol field ではありません。
adapter が current Runtime context を渡す場合、validator は `runtimeVersion` と
`runtimeDigest` の一致も要求します。standalone value helper は non-empty かつ
versioned digest の shape だけを保証します。

## Runtime identity

`inspect`、`doctor`、MCP `initialize`、verification evidence は runtime version、runtime digest、protocol version を示します。
`ai-cockpit --version` は短い executable version だけを出します。

## Release acceptance の境界

Linux と macOS ではビルド済みの `cockpit-release adopter-acceptance` を使います。
Windows のローカルドライブでは `x86_64-pc-windows-msvc` 向けに `cockpit-release.exe adopter-acceptance` を使います。
ネイティブの `cleanup.json` には、種類を明示したディレクトリ識別子が入ります。Ctrl+C と Ctrl+Break は中断を要求し、失敗の記録とクリーンアップのチェックポイントに進みます。
Win32 の種類が明記された失敗記録から再開する場合は、元の出力ディレクトリを使います。
数値のデバイス番号と inode を持つクリーンアップ記録からは、このバージョンでは再開できません。
元の記録と出力ディレクトリを保持してください。旧バージョンが作成した記録には、そのバージョンの
Git Bash 用インストール受け入れツールを使います。Windows の新規ネイティブ実行では、同じリビジョンと作業ツリー内容を持つ `--unc-source-repo <UNC checkout>` と `--source-repo <ローカル checkout>` を指定できます。インストールはローカル側で行い、元の共有が変化していないことを `isolation.json#originalUncSource` に記録します。UNC checkout 一つで新規実行するには `--source-repo <UNC checkout>` を指定します。ネイティブコマンドは、ステージ済み・変更済み・未追跡の通常ファイルを含む自己完結した Git checkout をローカルドライブに作成し、受け入れ検証の一時ディレクトリと一緒に削除します。自動作成には通常の `.git` ディレクトリが必要で、リンクと外部 Git オブジェクトストアは拒否します。この範囲外の UNC 構成は、ネイティブコマンドではサポートされていません。
public Release binary を download して pin し、isolated directory で adopter lifecycle を実行し、`acceptance.json` と `SHA256SUMS` を生成します。
workspace build や local target binary で代用してはならず、acceptance failure が公開済み Release truth を変更することもありません。

lifecycle は省略できません。verification 前に `finalize-plan` を実行し、通常の Work Item は archive 後に
`finalize` と `finalize-verify` を通過して head が `deleted` であることを確認してから structured `close`
を行います。歴史 shared-worktree または direct-merge receipt は Git facts の検証後に、文書化された
低 assurance の retained 例外を使えます。retained が新しい Work Item の close を認可することはありません。

acceptance receipt には各 isolated root の typed before/after manifest も記録されます。`HOME` と `XDG_CONFIG_HOME` の
`allowedPrefixes` は空で、変更されてはいけません。Runtime が書き込めるのは `TMPDIR` と `CARGO_HOME` だけで、allowlist は
`<TMPDIR>/**` と `<CARGO_HOME>/**` に限定されます。cleanup の結果は `cleanup.json` と `cleanupState`/`cleanupError` に記録され、
cleanup failure は acceptance を失敗させますが、公開済み Release truth を unpublish または書き換えません。

Runtime は Work Item が `finish_ready` に到達した後の `finalize-plan` を拒否します。
verification 前に resource context を bind し、記録済みの verification cycle の無効化を防ぎます。checkpointed の Work Item は、明示的な recovery/setup として verification 前に provisional context を bind できます。`pending:<stable-reference>` sentinel は `unknown` と同じく provisional です。provider に束縛された resource ではないため、`finish` または `archive` の前に実際の context へ置き換えてください。

有効な Work Item が reviewed resource の binding 前に archive された場合、Runtime-aware
entrypoint は一度だけ bounded repair を実行できます。immutable な Contract と archive manifest
を検証したうえで digest-bound な `.ai/decisions/<work-item>.resource-context.json` を追加し、
archive bytes は書き換えません。同じ context の replay は idempotent ですが、この record だけで
`finalize`、cleanup、`close` は認可されません。

`cockpit-final-replacement-acceptance --source <checkout> --repo <repository>`
は、インストール済み Runtime の識別情報、conformance の結果、追跡パスにコピーが
ないことの検査結果を `acceptance.json` と `SHA256SUMS` に記録します。
外部の参照コーパスは設定しません。

## Activation の連続性と現時点 baseline の復旧

amendment journal があるネイティブ `not_ready` activation は、正確な A/B Contract、owner、Runtime、journal、観測を結ぶ typed prepared/committed 遷移を記録します。この境界で変更できるのは `state`、`baseRevision`、`repositorySnapshotDigest` だけです。他の人間の計画項目は先に amend します。現在の Contract にレビューがあっても、欠落・部分・別 owner・不一致の証拠は fail closed です。

有限条件を満たす legacy gap には専用の明示的な metadata 経路があります。

```sh
ai-cockpit work-item activation-recovery plan --repo <repository> --id <work-item>
ai-cockpit work-item activation-recovery record --repo <repository> --id <work-item> --input <decision.json>
```

Plan は読み取り専用です。決定的な request は有限の差分（該当する場合も正確な legacy CSV 分割だけ）、現在の Contract/Summary/HEAD/owner/registration、ネイティブ環境とソース snapshot、raw evidence digest、checkpoint/start anchor、残る不明点を列挙します。request が変われば再レビューが必要です。anchor 欠落、余分な計画変更、checkpoint 後の gap、pending transaction は復旧許可を取得しません。

実際の権限を持つ人間が完全な request に対して `accept_present_baseline` を返した後だけ、実際の応答を `.ai/evidence/<work-item>/` 以下の厳密な source JSON に保存します。項目は `schemaVersion: 1`、`kind: "human_activation_recovery_response_source"`、`requestDigest`、`response`、`humanActor`、`respondedAt`、`provenance` です。provenance は実際の request/reply または原記録を示し、応答の捏造や過去のレビュー再利用を禁じます。decision 入力は正確に `schemaVersion: 1`、`decisionId: "activation-present-baseline-review"`、`response: "accept_present_baseline"`、`requestDigest`、`humanActor`、`recorderActor`、`assurance: "self_declared"`、`authoritySourcePath`、`authoritySourceDigest`、`respondedAt`、`reason` を要求します。source digest は元ファイル bytes の SHA-256 で、actor・応答・request・時刻が一致しなければなりません。不明な項目は拒否します。

Record はネイティブ lock 内で currentness を再確認し、独立した現時点の phase evidence を追記します。過去の receipt を書き換えず、過去の A→B を認証せず、業務権限や現在の Contract C の承認を与えません。`historicalTransitionAuthentication` は `unknown`、`businessAuthorityGranted` は `false`、`freshContractReviewRequired` は `true` のままです。新しい preflight と別途の現在 Contract レビューだけが通常 admission を回復します。actor label と自己申告 assurance は本人認証ではありません。source の元 bytes と部分・失敗 phase を保存します。

MCP は同じサービスで `work_item_activation_recovery_plan`（`workItemId`）と `work_item_activation_recovery_record`（`workItemId` と厳密な `decision`）を提供します。2 件追加後の正確な tool 数は 35 です。未対応の旧 surface と raw governance-controls 呼出しは復旧権限を供給しません。


## 完全な開始計画と明示的な委任開発レビュー

CLI `start --scenario-coverage <json-file>` は既存の型
`ScenarioCoverageEntry` の配列を受け取る。MCP `work_item_start.scenarioCoverage` も同じ型と
リポジトリ検証を使う。初期状態は unverified、evidence は空で、最初の preflight 前に保存する。
不正入力ではライフサイクル記録を作らない。省略時は従来の形を維持する。

CLI `start --development-review <json-file>` と MCP `developmentReview` は
`governanceProfile.developmentReview` の明示的な Work Item ポリシーを選ぶ。既定は strict のまま。
選択を含む正確な基準 Contract に対する正式なネイティブ所有者レビューが必要。
actor や出典文字列、任意の承認ファイルだけでは権限にならない。

```json
{"schemaVersion":1,"reviewerActor":"agent:reviewer","authoritySource":"user:explicit-bounded-delegation","allowedChanges":["append_scenarios","fill_verification_plan","append_verification"],"preapprovedCommands":["cargo test --locked"]}
```

typed amendment の任意 `developmentReview` は AuthorityEvidence を再利用する。
明示 agent／出典、`assurance=self_declared`、唯一の操作 `review_development_amendment` が必要。
許可は三種類のみ：必須・未検証・証拠なしで正確な宣言済み／事前承認コマンドを使うシナリオの追加、
既存の空の verificationPlan への同種コマンドの補完、有限集合の正確な事前承認コマンドの追加。
既存の順序と検査を保つ。scope、権限、リスク、ポリシー、受入基準、任意コマンド変更は従来の人間確認／拒否に従う。

Runtime は既存ロック内で別の `delegatedReview` を prepared／committed 履歴に保存し、
所有者基準と回执、ポリシー、repo／WI、要求、前後 Contract、ソース snapshot、Runtime を結び付ける。
欠落・改名・改変・別項目・不完全な記録は拒否する。元の所有者記録は不変で、agent レビューは
`decisionEvidence` にならず、close、Finding、失敗検証、強い人間／provider ポリシー、宿主／GitHub 承認を満たさない。

これはローカル出典であり外部本人認証ではない。全ローカル記録の書換えに対する保証もない。
共有 Runtime と本番設定は変更しない。本番利用には別途明示選択と新しい所有者レビューが必要で、agent の技術判断は誤り得る。
WI 間の期限／取消と外部 B は対象外。隔離テストでの確認回数削減は実際の利益測定ではない。


## 範囲を限定したタスク認可

完全なネイティブ `governanceProfile.taskAuthorization` を明示して選択します。従来モードと strict モードは変更しません。CLI `start --task-authorization <policy.json>` または MCP `work_item_start.taskAuthorization` で型付き宣言を保存します。新しい所有者判断が必要な場合は staged 起項（MCP `prepare:false`、CLI は `--prepare` を省略）でシナリオ・コマンド・入力参照を先に保存し、その後 preflight、実際のレビュー、checkpoint を行います。MCP の既存既定値 `prepare:true` は互換です。

ポリシーは `schemaVersion:1`、明示的な `agentActor`、`authoritySource`、有限の `allowedActions` とその部分集合 `closeoutActions`、任意の RFC3339 `expiresAt` を含みます。公開操作には `publicTarget` の `provider`、`repository`、`baseBranch` が必要です。ネイティブ所有者判断は repository・WI・目標・ファイル・操作・検証基準を束縛します。caller ファイルや actor 文字列は人間／外部の本人認証ではなく、ホストや provider の権限を与えません。

対応操作は型付き caller（`schemaVersion`、`actor`、`authoritySource`、`assurance:"self_declared"`）を CLI `--task-caller <caller.json>` または MCP `taskCaller` で渡します。Runtime は同じ WI ロック内で再確認し、検証の実プロセス起動とキャッシュ変化時の再実行にも適用します。caller のない呼出しは設定済み actor を継承しません。未対応の Task モード旧 closeout 登録は明示的に拒否します。資源対象は現在、所有者が認めた repository/base に一致する GitHub PR URL に限定し、新しい資源は archive 後に元の Contract を変更せず束縛します。

セッション再開では単一 WI の CLI `work-item status --json --authorization-request <request.json>` または MCP `work_item_status.authorizationRequest` を利用します。要求は `schemaVersion:1`、`caller`、`action`、正確な相対 `paths`、任意の `publicTarget` を含み、全 WI 問合せとは併用できません。応答は認可・証拠の新鮮度・現在の操作准入・`nextAction`（継続、再検証、現在の gate 解決、個別操作の入力・段階確認（`check_operation_boundary`）、host 境界確認、停止）を分離します。問合せ結果は再利用可能な許可証ではありません。範囲内の通常 commit は認可を維持しますが、証拠は再検証が必要になり得ます。範囲・権限・目標・受入基準やコマンド変更は既存の所有者／限定的な機械レビュー規則に従います。

Contract の `scope` には正確なパス、`src/**` のような対応済みディレクトリ接頭辞、または固定ディレクトリ下のファイル名コンポーネント内の `*` を指定できます。`*` は `/` をまたぎません。authorization request の `paths` は引き続き正確な相対パスです。Runtime は具体的なパスの membership と pattern 同士の overlap を分けて判定します。危険な形式や未対応形式は unknown のままで認可しません。`outOfScope` に一致する場合、または非該当を確認できない場合も拒否します。同じ WI の digest receipt は限定された filename pattern で扱えるため、digest ごとに scope を追加する必要はありません。

認可は交付完了・撤回・期限の最初の事象で終了します。controls の `taskAuthorizationTermination` に `schemaVersion:1`、現在の `grantId`、`decision:"withdrawn"` または `"completed"`、明示 caller、reason を記録します。不変の記録は冪等で、権限を狭めるだけであり、認可復活や業務成功を作りません。各境界で期限を確認し、残り時間が不変の宣言済み予算より短い場合は子プロセスを開始しません。実行中の操作は安全な境界で観測し、盲目的にロールバックしません。

### 追記専用の一括認可ライフサイクル

明示した同一 repository の WI 一覧に対し、`work-item authorization-manifest plan --repo <repo> --input <request.json>` で決定的な読み取り専用 manifest を作ります。同じ manifest を `work-item authorization-manifest review --repo <repo> --manifest <manifest.json> --review <review.json>` で審査します。不変 receipt は判断を束縛し、列挙した各 WI に個別の子 grant を発行します。MCP では `work_item_authorization_manifest_plan` と `work_item_authorization_manifest_review` を使います。

各 member は `work-item authorization-manifest start|check|outcome|inspect|terminate --repo <repo> --input <request.json>` で個別に操作します。`start` と `check` は作業前に quota reservation を追記し、`outcome` は予約済み attempt の結果を記録します。不確定な結果は process、operation receipt、永続状態を inspect するまで再試行できません。retry は正確に同じ内容の check に限られ、先の失敗を保持します。`terminate` は選択した member の子 grant だけを失効します。`work-item authorization-manifest ledger --repo <repo> --manifest-digest <digest> --work-item-id <id>` で追記履歴を確認できます。MCP 対応名は `work_item_authorization_batch_start`、`_check`、`_outcome`、`_inspect`、`_terminate`、`_ledger` です。

各要求は対応する厳格な `TaskAuthorizationBatch*` JSON schema を使います。member、budget、action、caller、target、expiry は manifest に束縛され、判断による member 追加や権限移転はできません。結果は member ごとに独立し、すべての必須 member と check が実際に満たされた場合にのみ集計成功になります。self-declared caller は人間や host の本人認証ではありません。

archive 後は宣言済み残余交付／資源操作だけが可能です。別途有効なネイティブの人間 close 後は、事前認可済み closeout 公開と補助資源整理だけを許し、ソース作業を再開できません。交付完了時は completed を記録し、撤回や期限で停止します。人間 close は別判断です。本 WI はこの機能で自己承認せず、共有 Runtime・外部 B・本番権限を有効化しません。

### 明示的な使用量ソースの取込み

`ai-cockpit work-item usage import --repo <repository> --input <request.json>` と MCP `work_item_usage_import` は同じ厳密な `UsageImportRequest` を使います。schemaVersion 1、repositoryId、workItemId、sourceFormat `openai-response-json-v1`、安全なリポジトリ相対 sourceRef、正確な sourceDigest、role、phase を指定します。actor と configuredModel は任意です。token 数、reportedModel、sourceEventId、保証の上書きは許可しません。

単一の completed Responses オブジェクトを有限ソースとし、ファイル名ではなく応答 ID で呼出を識別します。usage のキャッシュと推論は入力／出力の部分集合で二重加算しません。同一入力の再生は冪等、競合や別 WI は拒否します。バイトとラベルは呼出元の申告で、認証済み計測ではありません。欠けた数は不明のままで、累積 Codex JSONL、未提供のホスト出力、履歴使用量を推測しません。バックグラウンド API、資格情報、会話ディレクトリの読取りは追加しません。close 後の通常記録は禁止し、凍結済み報告を保持します。照会は標準で安全なメタデータと参照のみを返します。
