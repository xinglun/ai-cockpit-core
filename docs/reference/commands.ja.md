---
author: Ray
title: "Command reference"
description: "現在の CLI command surface と mutation/evidence boundary。"
audience:
  - adopter
  - maintainer
status: current
authority: canonical
verificationGate: docs_acceptance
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
| `ai-cockpit submit-project-rule` | `--repo`, `--task-caller`, `--work-item`, `-h / --help` |  |
| `ai-cockpit preflight` | `--contract`, `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit observe` | `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit isolation-manifest` | `--check-containment-of`, `--mask-ancestors-of`, `--output`, `--paths-file`, `--root`, `--source-checkout-output`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit attach` | `--development-base`, `--list-development-bases`, `--non-interactive`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit status` | `--json`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit compatibility` | `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit migrate` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit migrate plan` | `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit migrate apply` | `--approved`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit start` | `--acceptance`, `--authority`, `--deliverable`, `--development-review`, `--goal`, `--id`, `--intent`, `--out-of-scope`, `--prepare`, `--repo`, `--required-evidence`, `--risk`, `--scenario-coverage`, `--scope`, `--source`, `--task-authorization`, `--task-caller`, `--verification`, `-h / --help` |  |
| `ai-cockpit checkpoint` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit finish` | `--id`, `--json`, `--language`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit archive` | `--id`, `--json`, `--language`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit archive-historical` | `--id`, `--json`, `--language`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit close` | `--actor`, `--authority-source`, `--decided-at`, `--evidence-ref`, `--human-decision`, `--id`, `--json`, `--language`, `--policy-ref`, `--reason`, `--repo`, `--resume-condition`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit verify` | `--archived-recovery`, `--args`, `--base-revision`, `--command`, `--fresh`, `--node`, `--plan-only`, `--record-existing-attempt`, `--repo`, `--stage`, `--task-caller`, `--timeout-seconds`, `--work-item`, `--workers`, `-h / --help` |  |
| `ai-cockpit gate` | `--base-revision`, `--contract`, `--repo`, `--report`, `--runner`, `--stage`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit gate-report` | `--repo`, `--report`, `--route-receipt`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit gate-plan` | `--base`, `--contract`, `--head`, `--hosted-verification-orchestration`, `--hosted-verification-repository`, `--manifest`, `--receipt`, `--repo`, `--risk`, `--stage`, `--task-caller`, `--validate-receipt`, `-h / --help` |  |
| `ai-cockpit local-gates` | `--base`, `--contract-gate-report`, `--contract`, `--expected-head`, `--final-candidate`, `--impact-receipt`, `--manifest`, `--repo`, `--report`, `--result`, `--risk`, `--route-receipt`, `--stage`, `--task-caller`, `--timeout-seconds`, `-h / --help` |  |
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
| `ai-cockpit work-item publish-branch` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item branch-publication-decision` | `--actor`, `--authority-source`, `--human-decision`, `--id`, `--reason`, `--repo`, `--request`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item rule-change-decision` | `--actor`, `--authority-source`, `--human-decision`, `--id`, `--reason`, `--repo`, `--request`, `--task-caller`, `-h / --help` |  |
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
| `ai-cockpit work-item material-review preserve` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item material-review plan` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item material-review record` | `--id`, `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item material-review freeze` | `--apply`, `--id`, `--message`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item authorization-manifest` | `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item authorization-manifest initial-plan` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item authorization-manifest initial-review` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item authorization-manifest plan` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item authorization-manifest review` | `--manifest`, `--repo`, `--review`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item authorization-manifest start` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item authorization-manifest check` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item authorization-manifest outcome` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item authorization-manifest inspect` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item authorization-manifest terminate` | `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item authorization-manifest ledger` | `--manifest-digest`, `--repo`, `--task-caller`, `--work-item-id`, `-h / --help` |  |
| `ai-cockpit work-item settle-archive` | `--apply`, `--id`, `--repo`, `--settlement-binding-digest`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item reconcile-artifacts` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item retire` | `--id`, `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item hosted-handoff-register` | `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item superseded-review-plan` | `--close`, `--id`, `--observe`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item withdrawn-review` | `--apply`, `--confirm-url`, `--expected-head`, `--id`, `--reason`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item finalize-plan` | `--id`, `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item finalize` | `--id`, `--input`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item finalize-verify` | `--id`, `--observe-remote`, `--repo`, `--task-caller`, `-h / --help` |  |
| `ai-cockpit work-item ordinary-cleanup` | `--apply-binding`, `--id`, `--repo`, `--task-caller`, `-h / --help` |  |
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
| `ai-cockpit work-item reopen` | `--delegated`, `--id`, `--input`, `--prepare-delegated`, `--repo`, `--resume-prepared`, `--task-caller`, `-h / --help` |  |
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
| `ai-cockpit knowledge query` | `--component`, `--context-work-item`, `--experience`, `--repo`, `--state`, `--task-caller`, `--topic`, `--v2`, `--work-item-id`, `-h / --help` |  |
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
| `ai-cockpit verify-managed` | `--base-revision`, `--plan-only`, `--repo`, `--runtime`, `--stage`, `--task-caller`, `--timeout-seconds`, `--work-item`, `--workers`, `-h / --help` |  |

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

通常の WI 検証で、`declaredCoverage.complete` は正規実行ノード一覧の選択が完了
していることを表し、依存関係や物理的な効果の網羅性を表しません。実行記録の
`passed` はコマンドの結果です。いずれもプロセスの全操作が権限制御されている
ことを証明しません。`partialExecutionObservation` は観測した明示的な入力参照と
実行ファイルのダイジェストを記録しますが、全依存関係や書き込みを列挙しません。
`effects` が空の場合、個別の効果が記録されていないだけで、効果が発生しなかった
ことを意味しません。`unmanagedDescendantsUnproved` はプロセス回収に関する
指標であり、この項目がなくても、いずれのプラットフォームでも物理的隔離の証明に
はなりません。WI の証跡の鮮度は別に判断し、欠落または古い証跡は現在の検証合格
とはみなしません。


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
| Derived projection | `knowledge query` | インデックス照会はリポジトリ内の `.ai/knowledge/` に派生データを生成または再利用し、`projection.writeBoundary=repository-local-derived` を返します。`--experience` は検証済みのアーカイブの事実を読み取るだけで、インデックスには書き込みません。どちらもガバナンス上の権限は変更しません。 |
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

MCP は `work_item_legacy_closeout_source_plan`（`workItemId`、任意の絶対 path `sourceRepo`、strict `request`）と `work_item_legacy_closeout_source_record`（`workItemId`、strict `plan`）を提供し、CLI と同じ repository service を使います。nested schema は `tools/list` で確認します。上限はネイティブの[リポジトリインベントリ](../../crates/cockpit-repository/src/legacy_closeout_source.rs)と [MCP トランスポート](../../crates/cockpit-mcp/src/lib.rs)で定義します。インベントリ、依存の探索、ファイル・ディレクトリの読み取りは有界で、上限超過は部分承認ではなくエラーになります。

完全登録後、元 source checkout は offline にできます。明示 external dependency の元の可用性要件は残ります。不正な canonical 名と ASCII case alias も proof 義務を保持します。ある登録世代の local anchor がすべて同時に消失・rollback した場合、独立した trusted registry なしには検出できません。後の extension の E/T を両方消し、以前の R/G が残る場合も含みます。その root は後の extension を記憶しません。独立保存した E の履歴は明示提出時だけ利用でき、status は外部 copy を自動発見しません。履歴の `not_ready` は履歴のままです。

## Release recovery の identity binding

Release workflow は governance identity（`work_item_id` または `contract_path`）を受け付け、復旧変更を別の Work Item が提供した場合は独立した source verification identity（`source_work_item_id` または `source_contract_path`）も指定できます。共通 resolver は一つの request-scoped active Contract index から両方を読み、検証します。source selector を省略した技術的 retry では同じ Work Item の governance Contract を source quality に使います。双方の source selector を指定する場合は同じ Contract を指す必要があります。欠落、不完全、stale、別 identity、不一致の binding は Rust compile 前の input preflight で拒否されます。Release evidence は governance binding と source quality route を別々に保持するため、後の recovery Contract が不変の Release acceptance Contract を拡大することはありません。

## Important options

## MCP tool の使い方

通常の作業項目を閉じた後のローカル片付けには、開発ベースから元の作業項目とその片付け対象を特定する正確なバインディングを指定して、`work_item_ordinary_cleanup` を使用します。引数は `tools/list` が返すスキーマに従います。すでに許可された片付けだけを実行し、保留時は理由を記録したレシートを `isError: true` で返します。この結果はリモート側の片付けを証明しません。状態照会では片付けを実行しません。

保護されたアーカイブが確定済みで、専用ジャーナルの後処理だけが残る場合は、元の呼び出し主体で `ai-cockpit work-item settle-archive` を使用します。既定は読み取り専用の計画です。計画に表示された正確なダイジェストを `--apply --settlement-binding-digest` で指定すると、そのジャーナルだけを取り除きます。MCP は `work_item_settle_archive` に `taskCaller` を指定し、適用時のみ `action: "apply"` と `settlementBindingDigest` を指定します。アーカイブし直したり、Outcome を送ったりはしません。元の付与記録がない旧ジャーナル、互換性のない Runtime、取り消された権限は保留されます。


Agent は次の順序で capability を発見します。repository-bound の stdio server を起動し、`initialize`、`tools/list` の順に呼び出し、schema に従った引数で tool を呼び出します。各 `tools/call` は repository に bind され、repository operation の前に unknown field、型違い、必須 field 欠落、競合する alias を拒否します。

| Tool | 引数 | 典型的な call |
| --- | --- | --- |
| `status`、`work_item_list`、`repository_observe`、`capability_show` | `{}`。`capability_show` は read-only interface description 用に `surface`、`format`、`language` も任意で受け付けます。 | repository の事実または capability registry を読む。 |
| `project_rule_submit` | `workItemId`, `apply: true` | 通常の Work Item に対し、ステージ済みのルールを検証し、設定済みのローカル Git または正式な SSH 宛先に反映します。Git の状態を変更します。 |
| `gitlab_merge_observe` | `mergeRequestIid`（正の整数） | ホストに結び付けられた GitLab MR を読み取り専用で観測する。未設定のホストは `unknown` を返す。 結び付けられた二つの MR と取り込み履歴を検証した後、ホストは同期元 ref の存在、または観測時点での不在を報告できる。不在の判定には同じ認証主体による対象 ref の完全な可視性が必要であり、削除の証明や終結権限にはならない。 |
| `work_item_get`、`work_item_validate` | `workItemId`（または旧形式の `id`）を一つだけ指定します。 | `{"workItemId":"WI-990003-example"}` |
| `work_item_outcome` | `workItemId`（または旧形式の `id`）を一つだけ指定します。言語、表示形式、ライフサイクル時刻のタイムゾーンのオプションは、生成された `work-item-outcome` のインターフェース事実を参照してください。変更不可のアーカイブ配信には `delivery: true` を指定し、`displayTimezone` は渡しません。渡された `deliveryProgress` は送信の根拠になりません。ホストの受付が不明な場合は、完全なローカル結果を使い、再送しないでください。 | `{"workItemId":"WI-990003-example","view":"full","displayTimezone":"Asia/Tokyo"}` |
| `work_item_status` | `{"all":true}`、または Work Item id をちょうど 1 つ。 | `{"all":true}` |
| `preflight` | repository 相対の `contract` が必須。 | `{"contract":".ai/work-items/active/WI-990003-example.contract.json"}` |
| `blockers`、`safe_actions` | repository 相対の `contract` は任意。 | `{"contract":".ai/work-items/active/WI-990003-example.contract.json"}` |
| `knowledge_query` | インデックス照会では `topic`、`component`、`state`、`workItemId` を任意で指定できます。`view: "experience"` では検証済みアーカイブの事実を読み取り専用で取得し、絞り込みに使えるのは `workItemId` と `contextWorkItemId` だけです。後者は進行中の Work Item の現在の有効スコープに沿ってアーカイブを探します。 | `{"view":"experience","contextWorkItemId":"WI-990003-example"}` |
| `evidence_get` | `path`、`evidencePath`、`id` のいずれか 1 つ。 | `{"id":"WI-990003-example"}` |
| `delegated_evidence_list` | `workItemId` が必須。 | `{"workItemId":"WI-990003-example"}` |
| `work_item_controls`、`work_item_recover` | Work Item id を 1 つ、さらに object を 1 つ（それぞれ `controls`/`input`、または `receipt`/`input`）。 | `{"workItemId":"WI-990003-example","controls":{...}}` |
| `work_item_reopen` | `action: prepare` では `workItemId`、`targetIntent`、`taskCaller` を指定します。`action: resume` では prepare が返した元の UTF-8 `decisionBytes` も指定します。観測アダプターは信頼できるホストがリクエストとは独立して構成します。 | `prepare` / `resume` |
| `work_item_usage_record` | repository/Work Item identity、source event と label、unit、nullable token count、evidence ref/digest を含む strict な `request` object が必須です。CLI と同じ Runtime-admitted Rust service を使います。 | `{"request":{"schemaVersion":1,"repositoryId":"sha256:<digest>","workItemId":"WI-990003-example","sourceEventId":"turn-1","sourceKind":"agent-declared","role":"implementer","phase":"implementation","unit":"turn","evidenceRef":".ai/evidence/source.json","evidenceDigest":"sha256:<digest>"}}` |
| `work_item_material_review_plan` | active Work Item の read-only canonical request。`.ai` 以外の commit 済み source は clean で、raw scanner Unknown を保持します。 | `{"workItemId":"WI-990003-example"}` |
| `work_item_material_review_record` | 必須の `workItemId` と strict typed `decision`。CLI と同じ Rust service が Contract opt-in と fresh Runtime admission を再確認します。`reviewerActor` は self-declared で本人を認証せず、人/provider/release approval を与えません。Stage 1 は opt-in なしです。 | `{"workItemId":"WI-990003-example","decision":{"schemaVersion":1,"decision":"accept_permitted_unknowns","requestDigest":"sha256:<digest>","reviewerActor":"agent:Raydot","authoritySource":"user-delegation:<source>","assurance":"self_declared","evidenceRefs":[{"path":"docs/review.md","digest":"sha256:<digest>"}],"rationale":"Reviewed exact bounded syntax material.","residualRisk":"The bounded scanner remains incomplete."}}` |
| `audit_query` | 読み取り専用の exact Work Item/model/actor/event filter、Runtime `recordedAt` の inclusive `from` と exclusive `to`、1–100 件の limit、cursor、IANA `displayTimezone` を使います。不明な時刻とページ内の usage subtotal を区別します。 | `{"workItemId":"WI-990003-example","eventType":"work_item_started","limit":50,"displayTimezone":"Asia/Tokyo"}` |
| `work_item_closeout_recovery_plan`、`work_item_closeout_recover` | 両方とも `workItemId` と絶対 path の `sourceRepo` が必須。前者は読み取り専用、後者は検証済み evidence を MCP-bound destination へ書く明示操作です。 | `{"workItemId":"WI-990003-example","sourceRepo":"/absolute/path/to/source"}` |
| `verify` | `workItemId`、`command`、string 配列 `args`、有限な `timeoutSeconds`、boolean の `planOnly` は任意。command は allowlist 制。 `nodeId` は作業項目の単一の型付きローカルチェック（ワークスペース展開なし）を指定します。`workItemId` と `planOnly: true` が必須で、`command`、`args`、`timeoutSeconds` は併用できません。 | `{"workItemId":"WI-990003-example","command":"cargo","args":["test","--locked","--workspace"],"timeoutSeconds":600,"planOnly":true}` |
| `work_item_parallel` | `action` は `inspect`/`acquire`/`release`/`list`。前三者は id が必要で、`release` は `leaseId` も必要。 | `{"action":"inspect","workItemId":"WI-990003-example"}` |
| `work_item_amend`、`work_item_amendments` | amendment は `workItemId` と strict な typed `request` が必須です。history query は `workItemId` のみで読み取り専用です。 | `{"workItemId":"WI-990003-example","request":{...}}` |
| `work_item_environment_drift` | `action=check|record`、`workItemId`、`generation`。check は読み取り専用、record は観測 event を永続化します。 | `{"action":"check","workItemId":"WI-990003-example","generation":2}` |

人向けの結果には `work_item_outcome` を呼び、その text content を折りたたまず表示します。`--json` は自動化専用です。raw の `work_item_get` は handoff ではありません。`isError: true` は成功した空結果ではなく停止を意味します。MCP は host Agent を設定したり chat に自動投稿したり、intent、authority、acceptance、human decision を補完したりしません。結果が yellow、red、unknown、not_ready の場合、Agent/host は停止して human review を求めなければなりません。

- `verify --command <program> --args <comma-separated>` は explicit command を常に fresh に実行します。
  `--work-item <id>` は receipt を記録しますが、検出された Cargo/npm command は dynamic な
  profile-authorized path を使い、explicit custom command は常に fresh です。
  Contract に検証コマンドが宣言されている場合は、宣言順の完全な一覧だけを受け付けます。
  宣言がない場合は explicit command を実行し、receipt を記録します。
- `verify --timeout-seconds <n>` は `1..=900` 秒の有限 timeout を使います。省略時は
  Cargo の `test` でパッケージを選択すると 600 秒です。Cargo の `--` より前の
  `-p name`、`-pname`、`-p=name`、`--package name`、`--package=name` は同じ扱いで、
  それ以外のコマンドの既定値は 300 秒です。
  明示値はすべて override であり、有限な上限を Contract または
  repository policy が認可していなければなりません。Runtime 上限超過は spawn 前に拒否されます。有効 timeout は
  plan、receipt、command digest、reuse identity に bind され、deadline 到達時は fail closed で process tree を終了します。
  `CARGO_TARGET_DIR` を明示しない場合、Cargo verification は canonical checkout path から導出した target directory を使い、
  linked worktree 間で test binary を共有しません。明示した target が優先されます。
実行済みの検証の記録処理が中断し、その試行が記録先に紐付いている場合は、`verify --work-item <WI> --record-existing-attempt <attemptId>` を使います。MCP の `verify` では `workItemId` と `recordExistingAttempt` を指定します。保持された元の検証試行の正確な ID を用い、現在の権限で保持済みの証跡だけを記録します。検証コマンドは再実行せず、計画・実行オプションとは併用できません。試行または記録先の紐付きが確認できなければ、既存記録を保全し、無関係の作業を継続します。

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
- `work-item slot acquire|release|list` は Git 共通ディレクトリにある exclusive lease を管理します。
  lease は repository と Work Item に bind され、欠落・壊れた boundary、曖昧な path、stale state は fail closed
  になります。global な current Work Item は作りません。
- `start` は `--id`、`--intent`、`--goal` が必須です。green governed flow には `--authority authorized` が必要です。
- `start` または `work-item new` の前に Runtime は、ガバナンス管理外の変更、detached HEAD、scope や resource の正確な競合を確認します。設定済みの開発基準を優先し、検証できなければ別の基準へ切り替えません。未設定時は該当する既定またはローカル基準を解決します。通常の新規作業ブランチは、認められた基準の revision から開始します。
- close 待ちの archive には有効な close または明示的な recovery が必要ですが、それだけで無関係な作業を阻止しません。重複 scope には同じリポジトリに bind された正確な recovery decision が必要で、信頼できない scope や bind 済み resource の競合は拒否します。`work-item recover` の successor は recovery の継続であり、preflight が必要です。archive bytes は書き換えません。
- primary checkout が基準用に予約されている場合、通常作業には別ブランチの専用 linked worktree を使います。基準が未解決または曖昧な linked worktree は ready になりません。リモートがない場合は[ローカル専用手順](work-item-lifecycle-closure.ja.md)を参照してください。
- `work-item new --repo <path> --id <id> --mode <mode>` は `not_ready` skeleton を作ります。snapshot-derived facts だけを埋め、
  human field は空または `unknown` のままです。移行期の `start` も同じ writer を使います。repository-local の
  exclusive reservation により重複競合は fail closed になり、同じ ID では 1 件だけが成功し、異なる repository は独立して動作します。
- `start` が skeleton を activate するとき、既知の repository fact から Cargo の既定 verification command を選びます。
  `Cargo.lock` がある repository は `cargo test --locked --workspace`、lockfile がない Cargo repository は
  `cargo test --workspace` を使います。非 Cargo repository には Cargo command を推測せず、owner-approved check の宣言が必要です。
  この選択は deterministic であり、人間が所有する intent や acceptance の代替ではありません。
- `work-item outcome --repo <path> --id <id>` は、既定で人向けの要約を表示します。
  完全な報告には `--view full`、自動処理には `--json` を使います。status marker と言語規則は[人間向け Outcome](outcome-report.ja.md)を参照してください。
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
- `archive` と `archive-historical` はローカルで渡せる完全な Outcome を準備します。
  配信が管理下のアーカイブ処理に紐づき、`AI_COCKPIT_OUTCOME_HOST_PROGRAM` が実行可能な
  アダプターを指定している場合、各区分を JSON `assistant_message` リクエストとして送り、
  メッセージごとの実際の受領記録を求めます。アダプターがなければ `full_handoff_only` を
  返します。正確な配信記録がない過去のアーカイブは、アダプターがあってもローカルでの
  引き渡しに限ります。`work-item outcome --delivery` で配信 ID に紐づく進捗を照合できます。
  受理が不明な区分は再送せず、確認できない場合はローカルの引き渡しを利用します。
  アーカイブや検証は再実行しません。
- `work-item status --repo <path> --id <id>` は read-only で lifecycle、governance、activity health、fact count、blocker、unknown、evidence、source digest を返します。scheduler を動かさず、割合を発明しません。
- `work-item inspect --repo <path> --id <id>` は compatibility、implementation approach、parallel slot の read-only projection です。
  approach はメモリ上で計算され、`.ai/work-items/active/<id>.approach.json` は作成・更新されません。
  repository-local の approach artifact が必要な場合は、明示的な write boundary である
  `work-item approach` を使用します。
- 有効な close decision がない archived Work Item は未完了です。`safeActions` は残りの handoff を示します。resource-bound item では `finalize_resources` または `cleanup_resources`、`record_finalization`、`finalize_verify`、その後の `close_after_cleanup`（Deleted receipt が確認済みなら `close`）が必要です。外部 resource がなければ `close_after_review` が必要です。依存する後続作業は predecessor に表示された出口に従い、独立した Work Item は自身の entry check に従います。
- top-level `status` の `readiness` はリポジトリの状態であり、Work Item を認可しません。`readyOnBase` は名前付き checkout の revision と適用される基準、ガバナンス管理外の変更や他の阻害要因がないことを確認します。設定済み基準を優先し、設定済みまたはローカル専用の基準ではブランチも一致する必要があります。基準を解決できなければ ready ではありません。`unclosedArchivedWorkItems` は close/recovery 待ちを別に示し、それだけで readiness を阻止しません。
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

参照を更新する前に、このチェックアウトから `ai-cockpit` をビルドしてください。
`cargo run --locked --offline -p cockpit-cli --bin cockpit-interface-references -- --repo <path> --write`
で、公開 CLI 一覧とインターフェース事実を 3 言語とも更新します。
既定のビルド先以外にある場合は、同じソースからビルドしたバイナリを
`AI_COCKPIT_INTERFACE_DESCRIPTION_BIN` で指定します。ドキュメントゲートは同じ入力で
書き込みのない `--check` モードを使用します。

<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN work-item-outcome -->
### インターフェース事実: `work-item-outcome`

- Schema: `v1`
- Runtime: `ai-cockpit --version`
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

<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN work-item-material-review-freeze -->
### インターフェース事実: `work-item-material-review-freeze`

- Schema: `v1`
- Runtime: `ai-cockpit --version`
- パラメータ名、型、必須性、既定値、列挙値は構造化された事実であり、この説明は権限を与えません。

#### `cli` · トランスポート: `argv`

| パラメータ | 型 | 必須 | 既定値 | 列挙 | 別名 |
| --- | --- | --- | --- | --- | --- |
| `repo` | `string` | `yes` | `—` | `—` | `—` |
| `id` | `string` | `yes` | `—` | `—` | `—` |
| `message` | `string` | `no` | `—` | `—` | `—` |
| `apply` | `string` | `no` | `—` | `—` | `—` |

#### `mcp` · トランスポート: `json-rpc`

| パラメータ | 型 | 必須 | 既定値 | 列挙 | 別名 |
| --- | --- | --- | --- | --- | --- |
| `workItemId` | `string` | `yes` | `—` | `—` | `—` |
| `message` | `string` | `no` | `—` | `—` | `—` |
| `apply` | `object` | `no` | `—` | `—` | `—` |
| `taskCaller` | `object` | `no` | `—` | `—` | `—` |

<!-- AI_COCKPIT_INTERFACE_FACTS:END work-item-material-review-freeze -->

ローカルブランチに反映済みの候補コミットの予約ロックの解消を確認するには、同じ作業項目とワークツリーで、保存したプランに一致する Runtime を使い、`ai-cockpit work-item material-review freeze --repo <path> --id <id> --apply <saved-plan>` を実行します。元のチェックポイントが一致する場合、再実行は確認済みコミットと `nextAction: run_preflight` を返します。検証または finish でチェックポイントが進んだ後は、準備記録と現在の Git 状態から同じ候補コミットが反映済みであることを確認できる場合に限り、自分が所有する予約ロックだけを解消する処理を行い、`nextAction: refresh_status` を返します。`ai-cockpit work-item status --repo <path> --id <id>` で状態を確認し、preflight はやり直しません。`reservationCleanup` が `foreign_lock_preserved`（別の Git ロックを保持）、`ownership_unverified`（所有者を確認できない）、`pending`（安全に解消できない）のいずれでも、確認済みコミットの成功は取り消されません。対応する Runtime や確実な証拠がない場合（チェックポイントが進み、旧形式の記録に所有を裏付けるネイティブの証拠がない場合など）は、ソースとロックをそのまま残し、別途承認された復旧を待つ間は独立した作業を続けます。プランの作り直しや自動再試行は行いません。

<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN work-item-material-review-preserve -->
### インターフェース事実: `work-item-material-review-preserve`

- Schema: `v1`
- Runtime: `ai-cockpit --version`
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
| `taskCaller` | `object` | `no` | `—` | `—` | `—` |

<!-- AI_COCKPIT_INTERFACE_FACTS:END work-item-material-review-preserve -->

<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN work-item-usage-record -->
### インターフェース事実: `work-item-usage-record`

- Schema: `v1`
- Runtime: `ai-cockpit --version`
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
- Runtime: `ai-cockpit --version`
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
- Runtime: `ai-cockpit --version`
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
- Runtime: `ai-cockpit --version`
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
| `taskCaller` | `object` | `no` | `—` | `—` | `—` |

<!-- AI_COCKPIT_INTERFACE_FACTS:END work-item-material-review-record -->

<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN audit-query -->
### インターフェース事実: `audit-query`

- Schema: `v1`
- Runtime: `ai-cockpit --version`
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
- Runtime: `ai-cockpit --version`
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
- Runtime: `ai-cockpit --version`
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
- 読み取り専用 CI 観測アダプターを組み込んだ信頼できるホスト（標準バイナリは対象外）でのみ、`work-item reopen --repo <path> --id <id> --task-caller <caller.json> --prepare-delegated <prepare.json>` に `targetIntent` を渡します。承認済みの対象には、ホストのインスタンス、プロジェクト、基準ブランチ、リリースタグ、必須 CI の識別子が含まれます。返された `approvalPlan` を既存の controls で承認し、`--resume-prepared <resume.json>` に同じ `targetIntent` と元の UTF-8 `decisionBytes` を渡します。同一の計画は再試行できますが、承認の撤回や証拠の変更があれば再開しません。アダプターの未設定や一時的な接続不能は CI 失敗ではなく、GitHub には自動で切り替えません。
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
- `audit export --repo <path>`: 既存の監査マニフェストまたは絞り込んだページを標準出力に表示します。外部保管先への送信は行いません。
- `audit query --repo <path> [--work-item-id <id>] [--from <RFC3339>] [--to <RFC3339>]
  [--reported-model <model>] [--actor <actor>] [--event-type <type>]
  [--limit <1..100>] [--cursor <cursor>] [--display-timezone <IANA>]` は読み取り専用の typed page を返します。
  時間範囲は Runtime `recordedAt` のみに適用し、別の時刻から補完しません。source が変わると cursor は `stale_cursor` を返します。
  `capability show --surface audit-query` で CLI/MCP parameter を確認できます。
- `audit export` に query filter を指定すると同じ page 形式を使い、filter のない呼び出しは schema-v1 manifest を維持します。
  従来の `--output` は検証済みの出力先がないため、監査データを読み取る前に拒否します。ファイルを作成せず、標準出力にも切り替えません。
  `capability show --surface audit-export`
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

[運用手順を読む](command-workflows.ja.md#verification-前の-projection-と-failure-recovery).

## Close 後の documentation promotion

[運用手順を読む](command-workflows.ja.md#close-後の-documentation-promotion).

## Contract/Summary control validation

[運用手順を読む](command-workflows.ja.md#contractsummary-control-validation).

## Runtime identity

[運用手順を読む](command-workflows.ja.md#runtime-identity).

## Release acceptance の境界

[運用手順を読む](command-workflows.ja.md#release-acceptance-の境界).

## Activation の連続性と現時点 baseline の復旧

[運用手順を読む](command-workflows.ja.md#activation-の連続性と現時点-baseline-の復旧).

## 完全な開始計画と明示的な委任開発レビュー

[規則を読む](command-workflows.ja.md#完全な開始計画と明示的な委任開発レビュー)

## 範囲を限定したタスク認可

[規則を読む](agent-workflow-authorized-verification.ja.md#範囲を限定したタスク認可)

### 追記専用の一括認可ライフサイクル

[規則を読む](command-workflows.ja.md#追記専用の一括認可ライフサイクル)

### 明示的な使用量ソースの取込み

[運用手順を読む (`work_item_usage_import`)](command-workflows.ja.md#明示的な使用量ソースの取込み).
