---
author: AI Cockpit maintainers
title: "Agent ワークフローとレビュー境界"
description: "今後の AI Cockpit Work Item が継承する repository-local の運用規則。"
audience:
  - adopter
  - contributor
  - maintainer
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
capabilityClaims:
  - agent_workflow_boundaries
---

# Agent ワークフローとレビュー境界

これは参照元の運用規則を本プロジェクトに適用した投影です。ガバナンス上の
意図を保ちつつ、インストール済み Rust Runtime と本 repository の Protocol
語彙を使用します。

## 継承する規則

- Runtime が認める開発基点から始めます。設定済みの追跡 ref とローカル専用の場合は
  [作業項目のライフサイクル完了](work-item-lifecycle-closure.ja.md)を参照してください。
  開始時に確認するのはローカルの Git 情報であり、fetch は実行しません。
- [リポジトリのワークフロー](repository-workflow.ja.md)のうち、Contract に合った通常経路
  またはリソース付き経路を使います。いずれも preflight と編集前 checkpoint の後に実装します。
  必須のリモートレビューをローカルマージで代用せず、交付やクリーンアップを確認できない
  場合は、検証済み worktree とその正確な識別情報を保持します。外部リソース付きの履歴 PR には、
  正確なアーカイブ済み Contract と検証済み archive manifest が必要です。通常の Contract なし経路ではありません。
  リソース付き経路のクローズ順序は次のとおりです。
  archive → synchronize the bound target → perform exact provider cleanup under the accepted plan
  → record finalize receipt → finalize-verify → close
  検証前に `finalize-plan` で計画を記録します。Runtime upgrade で規則は緩和されず、silent deletionは禁止です。`retain` は明示的な Human Decision です。
- 互換アーカイブ、追記専用の復旧、アーカイブ済み successor の lineage は次を参照: [履歴 Work Item の復旧](agent-workflow-historical-recovery.ja.md).
- Work Item ごとに Contract を一つ作成し、必要に応じて専用の作業ブランチ/worktree を使います。ホスト上でレビューする場合は PR または MR を一件使います。
  scope、evidence ownership、repository context、serialized projection が分離し、
  Runtime が compatible と判定した独立 Work Item だけを並行できます。
- `start` または `work-item new` の前に `status.readiness` を確認します。未クローズの
  アーカイブ、既存のソース変更、detached HEAD、認められた基点と HEAD の不一致は、新しい
  Work Item を止めることがあります。曖昧または不正な基点では開始扱いにしません。復旧の
  successor は先行 Work Item の明示的な継続です。
- 追跡基点のある作業は、主 worktree や統合ブランチではなく、タスク専用 linked worktree を
  使用します。通常の close にも同じ構成が必要です。ローカル専用の主 worktree が利用できる
  条件は[作業項目のライフサイクル完了](work-item-lifecycle-closure.ja.md)を参照してください。
  停止を迂回するためにリモートとの紐づけを作ったり、基点を切り替えたりしません。
- `work-item new` も start boundary です。machine receipt と人向け出力には、残った Work Item、取得済みの非デフォルト remote-tracking branch、worktree、cleanup obligation を読むだけの `startAdvisory` が含まれます。remote branch の一覧はローカルに取得済みの ref に基づく観測であり、provider 側の完全な一覧を意味しません。実装前に `warnings` と `nextActions` を確認します。無関係な残留は advisory として継続できますが、exact resource conflict は先に解決しなければなりません。各 lifecycle command の完了後は、返された next action（または `status`）を読み、その action を実行してから次へ進みます。Work Item の成果が完了したことと branch/worktree の cleanup は別の事実です。cleanup の失敗は pending として記録し、完了した成果を未完了へ暗黙に戻してはいけません。
- 変更前に `.ai/README.md` と `.ai/glossary.md` を読み、`inspect`、`status`、
  `doctor` を実行します。宣言した scope 外を変更せず、test と evidence を保持し、
  Summary を更新し、Contract の project checks を実行します。
- `preflight` が `not_ready` または `needs_human_confirmation` を返した場合は停止し、
  Preflight Review を人に提示します。advisory の成功終了は実装の許可を意味しません。
- scaffold の intent、goal、scope、out-of-scope、acceptance、authority のいずれかが空なら、
  Runtime は `yellow` と `reviewState: needs_human_confirmation` を返し、ready として扱いません。
  `verification_pending` の yellow は Contract が宣言した evidence の収集だけに使え、
  `needs_human_confirmation` は checkpoint を越えられません。
- 事前 Contract review は repository、Work Item、Contract digest、snapshot digest を bind します。
  いずれかが変わった場合は checkpoint 前に preflight をやり直します。
- `reviewState` が `needs_human_confirmation` の場合、preflight は what happened、why it matters、
  options、recommendation、question、resume condition を含む構造化 `humanDecisionRequest` も返します。
  これは人向けの request であり approval ではありません。Agent は request を権限として扱わず、
  Contract を amend して preflight を再実行します。
- 証拠の規則: [判断とシナリオの証拠](agent-workflow-authorized-verification.ja.md).
- Recovery receipt は append-only chain です。canonical `<id>.recovery.json` が先行する retry の場合、CI は有効な digest-suffixed `<id>.recovery.<digest>.json` successor/supersession receipt を解決し、選択した path を各 parity projection に bind します。candidate が invalid または ambiguous なら fail-closed のままとし、gate は retry を terminal successor として扱いません。新しい検証後に retry の predecessor Contract、Summary、Outcome、Events digest が archive の記録と一致しなくなった場合、CI はその retry を消費済みの履歴 evidence として扱い、実際の finalization decision へ進みます。binding が一致し、Summary に blocked が明示された retry は現在の recovery 境界として残ります。
- manifest がまだ `archived` の Work Item でも、元の archive 後に有効な append-only `supersede` recovery decision を追加できます（provider の PR base と凍結された Contract base を一致させられない場合など）。Runtime は明示的な recovery 経路を通じて predecessor を close できますが、archive manifest やアーカイブ artifact bytes は書き換えません。resource context を持つ通常の archived Work Item に有効な provider finalization receipt がない場合、Outcome は yellow/not-ready のままです。無効な recovery candidate がこの finalization gate を回避することはありません。
- 人間向け Outcome は独立して提示し、`Outcome: 🟢`、`Outcome: 🟡`、または
  `Outcome: 🔴` で始め、unknown、evidence、human decision、次の action を含めます。
  欠落、折りたたみ表示のみ、stale、contradictory、malformed の Outcome は
  fail closed とし、進行を許可しません。
  top-level の `finish`、`archive`、`close` は stdout JSON を維持し、既定では
  この handoff を stderr に出力します。`--json` は機械専用 mode です。block された
  `finish` は永続化済みの赤/黄 Outcome を出力した後も元の nonzero failure を返します。
  CLI は host の会話 panel を強制展開できないため、host は stderr を提示するか
  `work-item outcome` を再生する必要があります。
- Rust の green terminal は reference の `status=completed` と
  `humanStatusColor=green` に相当し、さらに `state=Verified`、`decisionState=green`、
  current binding、直接の human-visible delivery を要求します。handoff には issue
  count、blocker/停止理由、解決済み issue、risk、verification、impact、next action を
  含めます。事実には evidence を付け、根拠のない benefit は inference と明示します。
- 問題が現在の Work Item の範囲内なら、その Contract を amend/revalidate して
  現在の Work Item で修正します。scope、authority、base が本当に異なる場合、
  独立変更の場合、安全な in-scope 修正が不可能な場合、失敗した delivery の再実施、
  または人の明示的な指示がある場合だけ successor を作成します。
- install と upgrade の acceptance は immutable な公開 Release tag と download
  binary を使います。merge 後の closure では archive evidence、decision、merged PR
  head、Work Item が bind した対象基準の同期、clean worktree、正確な branch 削除を検証します。
  archive evidence は immutable な archive manifest に対して検証し、merge による
  current repository snapshot の変更だけを理由に stale と再分類しません。どれかが
  失敗したら recovery のため未完了のままにします。

## 本プロジェクトでの適用

参照元にある `make ai-*` コマンドと `contractVersion: 2` template Protocol は、
本プロジェクトの command や schema 要件ではありません。本 Rust project は
インストール済み shared Runtime と次の明示的な lifecycle を使用します。

```text
start → preflight → checkpoint → verify → finish → archive → close
```

すべての repository-bound command に `--repo` を付けます。Runtime に global な
current repository、Work Item、project profile はありません。Contract の criteria
は原文を保持し、人間向け presentation 層だけを localize します。

Hosted quality boundary は動的で収束します。同じ Pull Request の実行は concurrency group に束ね、
superseded run は cancel しますが、`main` と release truth はこの PR policy で cancel しません。
最初の route-planning job が changed paths、stage、risk から `light`、`standard`、`strict` を選びます。
ドキュメントのみを変更する `light` route では Windows workspace job を省略し、選択された profile の必須検査は実行します。repository gate の前に、malformed/stale な active Summary、
不正な checkpoint 数、または green preflight のない `finish_ready` を route が拒否します。失敗は
一つの安定した root code と remediation で示され、fixture の意図的な negative output は複数の独立
failure として数えられません。adopter project は自身の Repository Context で同じ境界を継承し、
project 間で Work Item、Evidence、failure state を共有しません。

実装前の Contract review は、宣言された intent、scenario の形、acceptance
declaration、parallel boundary も検証します。壊れた scenario list、重複した
scenario、空の acceptance、無効な slot boundary は review finding であり、
Agent が推測で修復する事実ではありません。scenario coverage の必須性は
risk policy が決め、人間の宣言と fresh evidence が揃うまで Runtime は
yellow/red を維持します。

Agent Risk と checkpoint は同じ Rust lifecycle validator で強制されます。typed
required verification declaration は preflight、verify、finish、archive、close
で共有され、missing、duplicate、failed、invalidated gate は presentation field
によって許可にはなりません。typed `checkpointPolicy` は Verification strength
（`light`、`standard`、`strict`、`release`）と required stages/checks だけを選び、
Evidence Assurance を意味しません。
`work-item revalidate-amendment --repo <repo> --id <id> --reason <text>` は
Contract amendment evidence を append し、`before_edit` を置換しません。
verification 開始後は既存 required check を無効化し、fresh preflight と
verification を要求します。resume history と checkpoint timestamp も bind され、
stale predecessor evidence は current Work Item を authorize できません。
typed checkpoint evidence 導入前に作成された repository では、amendment が保存済みの
legacy checkpoint identity fields から typed `before_edit` entry を決定的に昇格できます。
これは intent、authority、verification を推測するものではありません。

Checkpoint snapshot には時間的な意味があります。有効な `before_edit` または
amendment entry はその認可境界の repository state を記録するため、認可された
編集と fresh preflight の後は現在の snapshot より古くなり得ます。終端 evidence
である `before_finish` だけは現在の Contract、repository identity、snapshot に
一致しなければならず、stale、foreign、malformed、duplicate、symlink entry は
fail closed します。

最終化も snapshot に依存します。最後の verification 後は、Runtime が生成した
finish/outcome/archive record を commit する前に `finish` と `archive` を実行します。
`.ai/` だけの commit でも snapshot identity は変わるため、verification と archive の間に
commit すると receipt は stale になります。現在の Work Item で再検証し、gate を迂回しては
いけません。archive 成功後にだけ archive record を commit し、その後 provider finalization
と hosted checks を行います。

### Contract amendment と environment drift

Active Contract は実装計画であり、変更が必要なら `work-item amend --request` に一意な
`changeId`、現在の `expectedContractDigest`、具体的な理由を付けて記録します。Runtime は
変更後の Contract 全体を検証し、古い digest を自動 rebase せず拒否します。identity、lifecycle、
観測事実、evidence は保護され、authority や gate などの sensitive 変更では既存 policy を再評価
します。同じ request の retry は同じ append-only receipt を返します。`work-item amendments` は
読み取り専用で、受理された変更後は fresh preflight と影響する verification が必要です。

Environment drift は Runtime が観測した実行事実から作り、caller 指定の digest は使いません。
CLI `check-environment-drift` と MCP `work_item_environment_drift` の `action=check` は
読み取り専用です。影響 action の前に `record-environment-drift` または MCP `action=record` を
明示実行し、append-only event を共有 repository state に永続化してから admission を更新します。
request-scoped observation ledger は cross-process event bus ではありません。各 consumer action の
直前に dependency admission を更新し、generation mismatch は fail-closed にします。無関係な action
は個別の fresh admission があれば続けられます。recovery は resolution を追記し、元 event を保持します。

amendment/drift action の admission 前に、明示された capability を確認します。Contract や manifest を読めるだけでは対応の証明になりません。未対応なら制約を模倣せず、Runtime が認める場合だけ直列で続行します。

## Resource finalization の境界

新しい Work Item は `close` の前に provider 側の branch と worktree の cleanup を
完了しなければなりません。`retained`、`blocked`、`unknown` の finalization result は
terminal success ではありません。明示的に close された未 merge の失敗 delivery は、
failure code が `unmerged_pull_request`、branch と worktree が削除済みで、merge commit
を claim しない場合に限り `abandoned` を使えます。これは merge 済みの成功ではなく、
失敗の terminal record です。Runtime は legacy library entry point と Runtime-bound
CLI の両方で条件を満たさない順序を拒否します。旧 Runtime が作った immutable な履歴については、
`work-item finalize` が close 後に identity-bound な deleted transition を 1 件だけ
append できます。これは限定された reconciliation であり、closed root digest を束縛し、
元の close bytes を保持し、PR の merge、branch の削除、worktree の除去を証明しなければ
なりません。新しい Work Item を認可したり、通常の cleanup-before-close ルールを弱めたり
するものではありません。

Finalization evidence は append-only chain です。canonical `<id>.finalize.json` は不変の chain root であり、後続の provider observation は predecessor digest と sequence を束縛した `<id>.finalize.<digest>.json` に保存されます。archived Contract は `baseRevision` を凍結します。provider PR receipt の `pullRequest.baseRevision` は実際の比較基準を保持し、`contractBaseRevision` のない旧 receipt は Contract base と完全一致しなければなりません。新しい receipt は `contractBaseRevision` を持てますが、その値は不変な Contract base に束縛されます。archive 前の rebase では active Contract の binding と review を更新し、archive 後の rebase は禁止して record を書き換えず fail-closed recovery を行います。`finalize-verify` と `close` は一意な線形 head を要求し、stale predecessor、fork、malformed record、symlink、Contract-base binding の欠落または不一致、identity drift は fail closed になります。pre-merge blocked root は連続する merge observation（`retained`）と cleanup（`deleted`）transition で進みます。canonical governance receipt の commit により PR head が進む場合、最初の unmerged-to-merged observation だけが `governanceAppendRevision` を宣言できます。PR、branch、worktree の各 head は同時に変わり、Git は旧 head が新 head の ancestor であることを証明します。この append 区間には、同一 Work Item の通常 finalization receipt と、Runtime が生成した完全な post-finalize evidence bundle だけを追加できます。bundle の path は `.ai/evidence/<id>/quality-route-post-finalize.json` と `.ai/evidence/<id>/repository-gates-post-finalize.json` に限定されます。受理される各 path は Git の `A`-only change で、tree entry は `100644` regular blob でなければなりません。両 evidence file は固定 schema に従い、archived Contract、PR base、bounded head、route receipt digest、manifest digest、selected profile、および passed required gates を束縛しなければなりません。これらは束縛済み observation であって、それ自体が authority ではなく、区間には引き続き finalization receipt の追加が必要です。bundle の欠落、別 Work Item または filename、malformed/duplicate-key JSON、binding mismatch、削除、変更、rename、symlink、無関係な変更、非 merge または後続の head drift は拒否されます。archive bytes は書き換えません。cleanup は受理済み head を保持します。

### セッション再開時にホスト統合の引継ぎを確認する

ホスト側リソースを明示した検証済みの終了準備状態の Work Item は、通常の PR/MR 統合の前に、元の worktree で確認済み HEAD を登録します。

```text
ai-cockpit work-item hosted-handoff-register --repo <original-worktree> --id <work-item>
```

MCP では同じ Work Item を `work_item_hosted_handoff_register` に渡します。Runtime は未統合のレビューを、検証済みソースと設定済みの統合先に照合します。登録するのはローカルの非公開の手掛かりであり、統合の証跡や権限ではありません。次に準備付きで Work Item を開始すると、未アーカイブでも元の項目を確認します。プラットフォームの統合事実と、追跡先の Git 履歴の着地が一致した場合のみ、既存のアーカイブ手順を案内します。最新のホスト照会ができない場合も、同じバインディングで確認済みの着地は保持し、正確な Git 追跡 ref と再照合します。照会結果は `latestProbe` で別に示します。追跡先が未同期または書き換えられた場合は未確認のままにし、拒否された応答は着地の証明にしません。この処理は統合、閉鎖、削除を実行しません。公開用ソースのみの配布でも、非公開の Work Item は閉じません。

## Pending parity 登録

移動先: [Pending parity 登録](agent-workflow-parity.ja.md#pending-parity-登録).

## クリーンな公開ソースのリリース

移動先: [クリーンな公開ソースのリリース](agent-workflow-publication.ja.md#クリーンな公開ソースのリリース).

## Work Item 管理経路のリリースタグ順序

移動先: [Work Item 管理経路のリリースタグ順序](agent-workflow-publication.ja.md#work-item-管理経路のリリースタグ順序).

## Agent provider surface

移動先: [Agent provider surface](agent-workflow-provider-operations.ja.md#agent-provider-surface).

## Cross-checkout closeout recovery

移動先: [Cross-checkout closeout recovery](agent-workflow-provider-operations.ja.md#cross-checkout-closeout-recovery).

## 完全な旧 v1 source の登録

移動先: [完全な旧 v1 source の登録](agent-workflow-parity.ja.md#完全な旧-v1-source-の登録).

## 安全境界

規則は language-neutral かつ repository-local に保ちます。secret や machine
credential を含めず、user-global Agent/MCP configuration を変更せず、managed Agent
prompt を governance authority として扱いません。V1 Runtime code、schema、installer、
template implementation を本 repository にコピーしません。
人から明示的に依頼されない限り、ユーザーの変更を revert しません。既定の指示読込集合は
`.ai/README.md`、`.ai/glossary.md`、`AGENTS.md`、現在の machine-readable governance
records です。`docs/archive/**` と reference material は、人または Contract が明示的に
含めない限り、過去/参考情報であり現在の指示権限を持ちません。status、receipt、archive
などの生成ファイルは Runtime が生成し、手編集しません。
参照元の hosted-verification snapshot 例外に相当する command は本 Rust project には
ありません。未公開の local snapshot を reviewed branch/PR workflow の代わりに push
しないでください。

## 明示的なライフサイクル配置の証拠

Schema-v3 の resource finalization は `postMergeSync.lifecycleLayout`（`separate` または `combined`）と `postMergeSync.documentation`（`projected` または `absent`）を使用します。schema-v1/v2 の規則は維持します。`combined` は実際の parent→commit の finish/archive 遷移を束縛し、中間 commit を作りません。Runtime は正規の Summary、Outcome、report、events、archive manifest、verification を一緒に検証します。凍結 report の履歴 active パスは有効です。既存 verification と失敗 attempt は元のバイト列と Runtime identity を保持し、新規 attempt は実行証拠に束縛されます。

元の PR identity は不変です。sync PR は実際の base、head、merge に束縛され、base は source merge を含みます。Runtime は競合のない Git merge 結果を証明し、競合や merge への追加内容を拒否します。merge tree と sync head tree が同一とは仮定しません。sync branch の変更は当該 WI の lifecycle artifact と必要な文書に限定します。

`absent` は文書免除ではなく明示的な証拠です。source head、lifecycle parent、archive、sync base/head、merge に WI ページ、parity 行、文書の active 参照がなく、Contract も欠席を許容する必要があります。履歴 evidence/report の参照は有効です。provider identity、新鮮度、曖昧性の確認、同じ Git common directory の残存 control checkout、Retained → Deleted、finalize-verify、独立した実際の Human close Decision を引き続き必須とします。


## 範囲を限定したタスク認可

移動先: [範囲を限定したタスク認可](agent-workflow-authorized-verification.ja.md#範囲を限定したタスク認可).

## 管理された軽量事前検査エントリ

移動先: [管理された軽量事前検査エントリ](agent-workflow-authorized-verification.ja.md#管理された軽量事前検査エントリ).

### 明示的な用量ソースとcoverage

移動先: [明示的な用量ソースとcoverage](agent-workflow-authorized-verification.ja.md#明示的な用量ソースとcoverage).

## 置換された PR・MR の後処理

移動先: [置換された PR・MR の後処理](agent-workflow-provider-operations.ja.md#置換された-prmr-の後処理).
