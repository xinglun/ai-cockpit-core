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

- repository が検出した remote の default branch の最新 commit から開始し、
  remote、default branch、base revision を Work Item Contract に記録します。
- delivery 順序は Contract によって変わり、すべての Work Item に同じ順序を適用しません。
  external resource がない場合は、latest remote default base → 専用 branch/worktree →
  implement → preflight → checkpoint → verify → finish → archive → close → synchronize
  default branch → remove the exact branch/worktree です。削除後、
  `ai-cockpit work-item ordinary-cleanup --repo <repository> --id <work-item>` を実行して
  結果を記録してから `ready_on_base` とします。resource-bound route は次の通りです。
  latest remote default base → 専用 branch/worktree → implement → finalize-plan → preflight
  → checkpoint → verify → finish → reviewed PR → merge → Contract が宣言した hosted、
  candidate、release、または public-artifact evidence → archive → synchronize default branch
  → perform exact provider cleanup under the accepted plan → record finalize receipt
  → finalize-verify → close → clean closure/control context。operator が merge と必要な
  acceptance の後に exact cleanup を行い、`finalize` はその観測結果を identity-bound receipt として
  記録します。Runtime は branch/worktree を削除しません。`finalize-verify` が close 前に receipt を検証し、
  `close` は terminal decision を記録するだけです。
  close 後の cleanup は closure/control context のみを指します。PR review 前に feature branch を
  local `main` へ merge せず、merge 前に branch を削除せず、provider の自動削除で finalization
  を迂回しません。remote step が失敗したら retry checkout と identity を保持します。適用される
  reviewed merge、default branch 同期、正確な cleanup が完了して初めて `ready_on_base` であり、
  detached worktree は ready ではありません。外部 resource を持つ歴史的 PR は、正確な archived
  Contract と有効な archive manifest による read-only archive route とし、通常の no-Contract
  route に分類してはいけません。
- active Work Item に完全な typed schema-v2 verification evidence があり、それが旧 Runtime
  で生成された場合は、明示的な `ai-cockpit archive-historical --repo <repository> --id <work-item>`
  compatibility command を使います。旧 receipt と repository、Contract、source の binding
  だけを検証し、source verification の再実行や evidence bytes の書き換えは行いません。
  通常の `archive` は current Runtime に bind されたままで、finalization と close も必要です。
- Work Item ごとに一つの Contract、専用 branch/worktree、一つの PR を使います。
  scope、evidence ownership、repository context、serialized projection が分離し、
  Runtime が compatible と判定した独立 Work Item だけを並行できます。
- `start` または `work-item new` の前に top-level `status.readiness` projection を確認します。close decision が有効でない archived Work Item、`.ai` 以外の既存変更、detached HEAD、または検出された remote default base と HEAD の不一致がある場合、通常の新しい Work Item は拒否されます。正の readiness claim は `readyOnBase` だけで、remote metadata が欠落または曖昧なら `unknown` とし、暗黙に green へ昇格しません。recovery successor は predecessor の明示的な継続です。
- 通常の `start` と `work-item new` は、専用の linked worktree と non-default branch から実行しなければなりません。repository の primary worktree は同期済み default branch 専用です。実装をここに bind すると、finalization で branch/worktree の正確な削除を証明できません。Runtime は Work Item を書く前に primary worktree と既知の default branch を拒否します。明確な remote default base がない linked worktree も拒否されます。これは fail-closed の topology check であり、provider bypass ではありません。
  通常の Work Item を `close` する前にも同じ topology boundary を適用します。primary worktree または検出された default branch にいる場合、Runtime は close decision や cleanup receipt を書く前に拒否します。専用の linked Work Item worktree に戻ってください。これにより不可能な binding を作らず、検証済みの成果を後続の cleanup 用に保持できます。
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
- 人は repository-local の `decisionEvidence` projection だけを使って、この限定された review を記録できます。
  strict receipt は `decisionId`、Work Item、repository、Contract digest、preflight decision digest、
  snapshot digest、actor、timestamp、reason を bind します。有効な receipt は checkpoint transition
  だけを許可し、test、scenario、verification、release の完了を証明しません。欠落、stale、foreign、
  malformed、symlink の receipt は停止したままです。
- review receipt は append-only です。Contract または repository snapshot が変わった場合、新しい receipt は digest suffix の decision path に保存され、以前の receipt は historical evidence として残り上書きされません。`work-item recover` は predecessor の Contract/Summary/Outcome/event digest と current Runtime に bind した strict な `retry`、`successor`、または `supersede` decision を記録します。`supersede` には bind 済み successor が必要で、predecessor を明示的な履歴終端状態として archive し、元の bytes を保持します。これは verification を自動で green にせず、predecessor を書き換えません。superseded は現在の成功・失敗ではなく、後続処理は successor が担います。
- Recovery receipt は append-only chain です。canonical `<id>.recovery.json` が先行する retry の場合、CI は有効な digest-suffixed `<id>.recovery.<digest>.json` successor/supersession receipt を解決し、選択した path を各 parity projection に bind します。candidate が invalid または ambiguous なら fail-closed のままとし、gate は retry を terminal successor として扱いません。新しい検証後に retry の predecessor Contract、Summary、Outcome、Events digest が archive の記録と一致しなくなった場合、CI はその retry を消費済みの履歴 evidence として扱い、実際の finalization decision へ進みます。binding が一致し、Summary に blocked が明示された retry は現在の recovery 境界として残ります。
- manifest がまだ `archived` の Work Item でも、元の archive 後に有効な append-only `supersede` recovery decision を追加できます（provider の PR base と凍結された Contract base を一致させられない場合など）。Runtime は明示的な recovery 経路を通じて predecessor を close できますが、archive manifest やアーカイブ artifact bytes は書き換えません。resource context を持つ通常の archived Work Item に有効な provider finalization receipt がない場合、Outcome は yellow/not-ready のままです。無効な recovery candidate がこの finalization gate を回避することはありません。
- review 済みの governance 修正により archived Contract を正当に変更した場合は、歴史 evidence を編集したり古い Contract digest で通常の `work-item recover` を再利用したりせず、`work-item revalidate-archived` を使用します。この command は現在の archive manifest/Contract と完全な historical verification evidence を bind した append-only の `contract_amendment_revalidation` successor decision を記録し、predecessor が pending close の間に `not_ready` successor を作成します。新しい intent、scope、verification、finalization、human close は successor が担当し、repository-bound な terminal evidence が揃ったときだけ predecessor の履歴 close を許可します。歴史が欠落または矛盾する場合は fail-closed のままで、predecessor bytes は書き換えません。
- すでに選択された recovery に複数段の successor が含まれる場合は、完全な lineage が揃ってから `work-item recover-selected-successor-lineage` を一度だけ使用します。これは append-only aggregate receipt であり、隣接する各 edge と各 archived node の正確な Contract、Summary、Outcome、Events、verification、archive、close、finalization、provider PR、human-decision evidence を bind しなければなりません。有効な aggregate は対象 node の pending close projection だけを進め、別の successor を作成せず、不完全な履歴を昇格せず、歴史 bytes を置き換えません。missing、stale、foreign、malformed、fork、ambiguous な member は引き続き fail-closed です。
- 実装後にしか実行できない high-risk の必須 scenario は、Contract の `scenarioCoverage` で
  `unverified` のままにできますが、空でない `expected`（または `expectedResult`）と具体的な
  `verificationPlan` の両方が必要です。これは実装計画の evidence であり完了 evidence ではありません。
  Summary scenario guard と `finish` は引き続き実行済み evidence を要求します。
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
  head、同期済み default branch、clean worktree、正確な branch 削除を検証します。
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

## Pending parity 登録

`docs/reference/pending-parity-registry.json` は、同じ scope の PR に三言語 parity row を
安全に追加できない archived code Work Item のための厳密に型付けされた一時 bridge です。
parity evidence ではなく、Implemented を意味しません。各 entry は repository、完全な
Work Item ID、GitHub PR、Contract base、canonical finalization head、正確な
archive/evidence/finalize path、3 つの正確な `In progress` row、RFC 3339 created time を
束縛します。`headRevision` は canonical receipt の PR、branch、worktree head と一致し、
`registryBaseRevision` は registry だけを変更する 1 commit の直接の親を別に束縛します。

通常の archive、verification、finalization 検証が常に先に実行されます。正確な feature
branch または pull-request entry だけが 3 つの `missing_parity_entry` を
`pending_parity_registration` に置き換えられます。unknown/duplicate field、foreign
identity、unsafe/symlink path、missing/mismatched record、別 ancestor、registry 以外の
append、partial parity、malformed JSON は fail closed です。default branch、merge 後、
またはいずれかの parity row が存在すると entry は `stale_pending_parity_registration`
になります。後続 change は 3 言語 row を原子的に追加して entry を削除し、predecessor
の `.ai` record を書き換えません。

parity を変更する Work Item は別の self-contained route を使用します。Contract の
scope/acceptance または active Summary の changed paths が
`docs/reference/reference-parity*` か parity registration を所有すると明示した場合、light
governance gate は verification 前に 3 つの lifecycle-bound row を要求します。standard と
strict は同じ static check を継承します。通常の code Work Item は `active_non_parity` と分類
され、documentation scope を強制されません。各 row は将来の archived Contract、verification、
canonical finalize、close path を列挙し、条件付き status
`In progress → verified close 後 Implemented` を使います。Git は row commit が verification
evidence の追加より厳密に前であることを証明しなければなりません。missing、partial、wrong
status、foreign path、post-archive-only row は fail closed です。同じ row を変更せずに active、
awaiting merge/close、closed の state を表現でき、archived evidence を書き換えません。この
route は pending registry の default-branch stale rule を緩和しません。

実運用では最低 2 つの commit を使います。最初の commit で三言語の conditional parity row と
documentation registration を先に記録し、その commit が feature branch から参照できることを
確認してから verification を実行し Runtime evidence を追加します。row registration と
verification evidence を同じ commit にまとめてはいけません。順序を誤った場合は immutable
delivery を保持し、履歴を書き換えず明示的な recovery successor を作成します。

Pull-request merge ref は default branch と feature snapshot を結合した tree であり、feature
snapshot の replay ではありません。default branch が後続の authoritative lifecycle decision
を追加する場合、各 parity row は pre-merge receipt を保持しながら、その decision も列挙する
必要があります。push head が green でも後続 close path の欠落は fail closed です。Runtime
recovery successor は predecessor bytes を保持し、delivery を昇格する前に正確な
base-plus-feature topology を検証します。

Recovery evidence は記録時だけでなく読み取り時にも再検証します。current recovery
candidate が Outcome projection または superseded archive behavior に影響する前に、Runtime
は regular-file/filename 境界、repository と current Runtime identity、predecessor の
Contract/Summary/Outcome/Events digest、timestamp、decision shape、正確な successor Contract
binding を再確認します。malformed、foreign、stale、tampered、ambiguous な candidate は安定した
`recovery_decision_invalid` 境界となり、active artifact を移動できません。historical archive
の immutable bytes と historical projection は保持され、この current-read rule が遡及的に
書き換えたり再分類したりすることはありません。

新しい Runtime が作成する successor には `predecessorWorkItemId`、
`predecessorContractDigest`、`recoveryDecisionPath` が必要です。これらの field より前に
作成された historical successor は、recovery receipt が predecessor/successor/repository の
digest を正確に bind し、successor に検証済み archive、strict verification evidence、confirmed
structured close が揃う場合だけ互換になります。新しい append-only supersede receipt には
`successorBindingMode: legacy_terminal_evidence` を記録します。欠落、foreign、stale、malformed、
symlink、または不完全な terminal evidence は `recovery_decision_invalid` のままです。これは
明示的に限定された historical compatibility projection であり、無条件の green ではなく、
predecessor bytes も書き換えません。

`retry` は明示的な lifecycle transition であり、green の宣言ではありません。失敗した
gate が active item を `finish_ready` に残した場合、Runtime は現在の Summary だけを合法な
`checkpointed` retry point に戻し、一時的な失敗 projection を消去します。blocked Outcome
と predecessor digest は append-only recovery receipt が参照し続け、新しい current Outcome
には fresh な `verify` と `finish` が必要です。それ以外の lifecycle state からの retry は
拒否されます。superseded manifest はコピーされた report digest を直接 bind するため、
生成された task-report digest を埋める目的で歴史的 Outcome bytes を書き換えません。

`finish.lifecycle` failure の後に人が認可した retry を行う場合、Runtime は明示的な
`recoveryRetryPending` marker を設定できます。この marker は記録済み recovery receipt
に対する fresh な verification を一度だけ許可するもので、green の preflight を合成しません。
置換 report と event binding が成功した後にだけ `finish` が marker を消去するため、途中までの
retry は可視のまま recovery できます。

Merge は Work Item の close ではありません。hosted check が通った後、正確な
branch と worktree は別の resource-finalization 境界で処理します。

```text
finalize-plan → finalize → finalize-verify → close
```

これは Runtime が提供する command です。すべて `--repo` を明示し、型付きで
identity-bound な context/receipt を要求します。暗黙の削除は行いません。Work Item は
verification 後にだけ archive でき、`finalize-verify` が identity-bound な `Deleted`
receipt を受理した後にだけ close できます。`Retained` は中間の merge observation または
旧 record の legacy fact に限られ、新しい close を認可しません。旧い close 済み record
だけは上記の限定的な deleted reconciliation を append できます。Archived verification
evidence は不変の historical truth として保持され、Runtime upgrade 後に current result として
再検証されません。新しい finalization receipt は close を実行する Runtime に必ず bind されます。
`pending:<stable-reference>` provider sentinel も `unknown` と同じ provisional であり、`finish` や `archive` を通過できません。verification と terminal lifecycle evidence を記録する前に、正確な reviewed resource context に置き換えてください。

structured close の後には、controlled documentation projection と default-branch
terminal check が必要です。

```text
close → promote closed docs → terminal CI
```

synchronized detached closure context で `cargo run --locked --offline -p
cockpit-repository --bin cockpit-promotion-evidence-input -- <repo> <id> --promote`
を実行し、続けて `cargo run --locked --offline -p cockpit-repository --bin
cockpit-promotion-evidence-input -- <repo> --check-all` を実行します。Rust command は regular non-symlink の
archive、verification、linear finalization、sequence-2 deleted、merge、structured
close identity を先に検証します。write boundary は exact 3 Work Item documents の
machine-owned lifecycle frontmatter と、3 reference-parity documents の exact Work
Item row だけです。body prose や `.ai` lifecycle truth は rewrite しません。invalid
input は write 前に fail closed となり、stale projection は quality gate に失敗します。
これは explicit repository workflow command であり、Runtime Core による自動 Markdown
mutation ではありません。

有界な terminal exception があります。documentation-promotion Work Item の archived
Contract が、自身の三言語ページと三つの parity ledger を含む正確な docs-only scope を
持つ場合、その Work Item 自体が projection boundary です。close 後も pre-archive の
conditional row は意図的に残り、`--check-all` は terminal evidence を検証しますが、
同じ Work Item を書き換えるための再帰的 successor は作成しません。混在、wildcard、または
不正な scope は通常どおり fail closed です。

## クリーンな公開ソースのリリース

公開ソースに非公開の作業項目や証跡をコミットせず、ソース専用リリース経路を使います。通常の PR CI の成功とマージ後に、ソースコミット、マージ済み PR、通常 CI の実行 ID、予定タグを指定して読み取り専用の事前確認を実行します。前回の正式タグは、GitHub で初回公開だと確認できた場合にだけ省略できます。事前確認ではソース、バージョン、正式対象、タグの衝突、型付き計画を明示し、タグの作成や公開権限の付与は行いません。Actions では `publish_candidate` の代わりに `source_only_preview=true` を選ぶと、正式ワークフローで同じ条件を確認し、パッケージは作成しません。

事前確認の成功後、権限を持つメンテナーまたは管理者が不変の注釈付きタグを作り、デフォルトブランチから `publish_candidate=true`、`source_only_pull_request`、`source_only_ci_run` で正式ワークフローを起動します。実際のタグ、起動者の権限、CI、チェックアウトしたソースは実行時に再確認します。厳格な品質ゲート、五対象のビルド、SBOM、ハッシュ、インストール、公開後受入は変わりません。非公開の作業項目はこの経路ではクローズしません。

## Work Item 管理経路のリリースタグ順序

PR の merge と有効な pre-merge finalization receipt の commit が完了してから Release
tag を作成します。Source quality は、不変の tag 上で receipt が identity-bound であり、
receipt に記録された PR head が tag commit の ancestor であることを Git が証明できる
場合に限り、`awaiting_merge_close` 境界として扱います。これは Work Item の close や
cleanup の免除ではありません。公開後の binary で `finalize`、`finalize-verify`、構造化
human `close` を続けて実行します。通常 branch、証明できない tag、malformed receipt は
引き続き fail-closed です。

- `finalize-plan` は正確な Work Item branch/worktree、provider PR、merge head、
  remote、default branch、cleanup 計画を記録します。branch や worktree を削除しません。
- `finalize` は PR、head、dirty state、protection の確認が通った後だけ、正確な
  merge 済み branch/worktree を処理します。branch の silent deletionは禁止です。
- `finalize-verify` は identity-bound finalization receipt と repository-local
  postcondition を検証します。provider-side state は delegated evidence に基づき、Runtime
  が provider を直接照会するわけではありません。同期済み default branch と clean worktree
  の readiness は別に確認します。provider error、identity mismatch、観測不完全は `unknown`
  として Work Item を recovery のため open に保ち、続行の許可にはしません。
- `retain` は owner、理由、scope、期限または review 条件を持つ明示的な Human
  Decision です。保持した resource を cleanup 成功に黙って変換せず、新しい `close` を
  認可しません。旧い close 済み record だけが上記の限定的な deleted reconciliation を
  受けられます。
- `finalize-verify` が `Deleted` で成功する前に `close` してはいけません。失敗時は retry
  identity と可視の yellow/red Outcome を保持します。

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

## 完全な旧 v1 source の登録

正確な destination に現在の権限がある場合だけ[旧 v1 source 登録コマンド](commands.ja.md#旧-v1-source-の明示的な現時点登録)を使います。完全な独立 source と full commit を保持し、write 前に元 plan と記録 bytes を別途保存します。登録は現在の `explicit_attestation` であり、履歴 producer・時刻・検証・provider facts を保持します。

read-only plan と明示 record は別の操作です。R を G より先に公開します。後の合法な Retained→Deleted は同じ guarded finalization writer で E を固定してから T を公開します。部分状態では独立保存した元 bytes/digest に bind する `resume` または `resume_extension` を使います。root 修復の pending は不完全な extension の承認でも closed/scope 解放でもありません。公開結果が不確実なら status を再読し、canonical file を保持します。

完全登録後は元 source を online に保つ必要はありません。明示 external dependency は引き続き検証が必要です。ordinary close・v2・未登録 v1 は自動移行しません。すべての local 登録 anchor の同時消失や rollback は検出できません。strict field と有限 budget はコマンド reference を参照してください。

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

完全なネイティブ `governanceProfile.taskAuthorization` を明示して選択します。従来モードと strict モードは変更しません。CLI `start --task-authorization <policy.json>` または MCP `work_item_start.taskAuthorization` で型付き宣言を保存します。新しい所有者判断が必要な場合は staged 起項（MCP `prepare:false`、CLI は `--prepare` を省略）でシナリオ・コマンド・入力参照を先に保存し、その後 preflight、実際のレビュー、checkpoint を行います。MCP の既存既定値 `prepare:true` は互換です。

ポリシーは `schemaVersion:1`、明示的な `agentActor`、`authoritySource`、有限の `allowedActions` とその部分集合 `closeoutActions`、任意の RFC3339 `expiresAt` を含みます。公開操作には `publicTarget` の `provider`、`repository`、`baseBranch` が必要です。ネイティブ所有者判断は repository・WI・目標・ファイル・操作・検証基準を束縛します。caller ファイルや actor 文字列は人間／外部の本人認証ではなく、ホストや provider の権限を与えません。

対応操作は型付き caller（`schemaVersion`、`actor`、`authoritySource`、`assurance:"self_declared"`）を CLI `--task-caller <caller.json>` または MCP `taskCaller` で渡します。Runtime は同じ WI ロック内で再確認し、検証の実プロセス起動とキャッシュ変化時の再実行にも適用します。caller のない呼出しは設定済み actor を継承しません。未対応の Task モード旧 closeout 登録は明示的に拒否します。資源対象は現在、所有者が認めた repository/base に一致する GitHub PR URL に限定し、新しい資源は archive 後に元の Contract を変更せず束縛します。

セッション再開では単一 WI の CLI `work-item status --json --authorization-request <request.json>` または MCP `work_item_status.authorizationRequest` を利用します。要求は `schemaVersion:1`、`caller`、`action`、正確な相対 `paths`、任意の `publicTarget` を含み、全 WI 問合せとは併用できません。応答は認可・証拠の新鮮度・現在の操作准入・`nextAction`（継続、再検証、現在の gate 解決、個別操作の入力・段階確認（`check_operation_boundary`）、host 境界確認、停止）を分離します。問合せ結果は再利用可能な許可証ではありません。範囲内の通常 commit は認可を維持しますが、証拠は再検証が必要になり得ます。範囲・権限・目標・受入基準やコマンド変更は既存の所有者／限定的な機械レビュー規則に従います。

認可は交付完了・撤回・期限の最初の事象で終了します。controls の `taskAuthorizationTermination` に `schemaVersion:1`、現在の `grantId`、`decision:"withdrawn"` または `"completed"`、明示 caller、reason を記録します。不変の記録は冪等で、権限を狭めるだけであり、認可復活や業務成功を作りません。各境界で期限を確認し、残り時間が不変の宣言済み予算より短い場合は子プロセスを開始しません。実行中の操作は安全な境界で観測し、盲目的にロールバックしません。

archive 後は宣言済み残余交付／資源操作だけが可能です。別途有効なネイティブの人間 close 後は、事前認可済み closeout 公開と補助資源整理だけを許し、ソース作業を再開できません。交付完了時は completed を記録し、撤回や期限で停止します。人間 close は別判断です。本 WI はこの機能で自己承認せず、共有 Runtime・外部 B・本番権限を有効化しません。


## 管理された軽量事前検査エントリ

checkpoint 前に完全な typed plan を保存します。受入 ID は `S01` などの正規形式とし、説明はシナリオ本文に置きます。初期 mapping は `plan` / `unverified` とし、正規の `work-item validate` と controls が不正 ID を拒否します。計画 mapping はテスト成功や人間の承認ではありません。

このリポジトリの宣言済み検証は次のエントリを使います。

```sh
"<承認済み固定Runtime>" verify-managed --runtime "<承認済み固定Runtime>" \
  --repo <ソースroot> --work-item <ID> --workers 1 --timeout-seconds <承認済み有限上限>
```

正規 validation と現在の `safeActions` を読み、許可され必要な場合だけ preflight を更新し、ソース checkout の正規の事前検査 3 項目で既存の文書／読取予算、workflow／テストconsumer整合性、action固定版を検査してから Runtime 検証を呼びます。失敗時は高価な検証を開始せず、成功を権限や再利用可能な許可証にしません。用量 unknown や未検証の計画シナリオだけで Runtime 准入を上書きしません。Task mode は明示 `--task-caller` を渡し、呼出元を推測しません。`--plan-only` は事前検査やプロジェクト検証を起動せず Runtime に渡します。任意コマンド上書きは拒否します。裸の CLI／MCP に暗黙のリポジトリhookはなく、hosted CI が同じソース側検査を明示的に組み合わせます。

### 明示的な用量ソースとcoverage

`work-item usage import`／`work_item_usage_import` は明示された `openai-response-json-v1` の単一completed response JSONのみを既存の書込lock内で一度読み、digestを照合します。計数はsource報告で、来歴は `caller_claim` のままです。信頼済みadapterや完全なtask合計ではありません。再実行は元response IDと原バイトに束縛します。累積session合計を一回の呼出しとせず、host session directoryやproviderへアクセスせず、欠損数を推定しません。取得不能の実用量は `unknown`、理由、coverage、cutoffをMarkdown／summary／full Outcomeで表示します。凍結native reportの原バイトとcutoffは維持し、過去の欠損fieldは `historical_usage_not_recorded` と表示して現在の記録で補完しません。

`start` の `startAdvisory.executionChecklist`（`--prepare` の場合は `start` 内）と `preflight` の `executionChecklist` は、現在の Contract に必要な準備を示します。該当する文書のパス、frontmatter、クリーンな parity テンプレートを使い、候補を進める前に指摘を解消してください。範囲を変更したら preflight をやり直します。`outside_declared_scope` は編集の許可ではなく、準備上の指摘がないことは検証の証拠ではありません。後続の証跡は指定の段階で取得します。 公開 CLI のヘルプに影響する範囲では、`publicHelpPreparation` に生成対象の三言語のコマンド一覧と、登録済みの `ci_public_help` コマンドを表示します。公開コマンドを変更したら一覧を更新し、CI に送る前にローカルでこのチェックを実行します。CI のゲートも従来どおり独立して実行します。

プッシュ前の回帰試験が登録されている変更では、チェックリストの `prePushChecks` に理由と Cargo コマンドを表示します。通常の許可取得後、`verify-managed` は実際の変更から対象の試験を選び、時間制限付きで実行します。失敗やソースの変化があればプロジェクト検証を開始しません。関係のない変更や `--plan-only` では追加実行せず、CI とリリースの必須チェックも省略しません。

文書のスコープは編集許可であり、作業項目台帳への登録を意味しません。文書を含む広いパターンだけでは登録は不要です。台帳の具体的なファイル、明示的なポリシー、既存の登録には従来の検査が適用されます。ソースのみを配布する場合は、プッシュ前に候補コミットのクリーンなチェックアウトで検査し、ローカルの作業項目や証跡をコピーして検査を通してはいけません。

```text
ai-cockpit __governance-integrity-source-only --repo . --report target/governance-integrity-report.json
```

検証証跡の `status` は準備の案内です。`pending_generation` は使用できる検証証跡がまだないことを示し、実行中であるとの断定ではありません。`ready` は現在の Contract、ソース状態と Runtime に対する既存の検証証跡チェックを通った場合にのみ表示します。`stale`、`contradictory`、`unknown` は証跡を利用できない状態です。検証後に次の安全な操作が `finish` なら、preflight をやり直すのではなく、`work-item status --json` の `verification` と `evidenceFreshness` を確認します。最終ゲートは別に判定します。

## 置換された PR・MR の後処理

対象リポジトリーを GitHub や main ブランチに限定しません。置換記録と双方の Contract で、リポジトリー、旧・新のレビュー、設定済みの開発基線を特定します。GitHub の PR と GitLab の MR はそれぞれのホストで確認します。ホストや紐付けが未確認の場合は、確認すべき項目を提示し、リモートを変更しません。

実行前に `ai-cockpit work-item superseded-review-plan --repo . --id <置換前のID>` で対象を確認します。後継作業項目の開始時と事前確認のチェックリストに、同じ計画と、ホストまたは Git の取得先が未確定の場合の理由を表示します。置換前の単一作業項目の状態からも CLI／MCP で確認できます。`--observe` は状態確認のみです。`--close` は後継作業項目について、本人が承認した `close_superseded_review` と明示したリポジトリー・基線が必要です。旧 PR／MR のクローズだけを行い、マージ・再開・ブランチ削除・過去の記録の変更は行いません。

クローズ API に、ヘッドを条件とする原子的な更新はありません。権限は対象レビューに対して付与され、実行前後にヘッドと状態を観測します。結果が不明な場合は同じ対象を `--observe` で確認してください。試行記録によりクローズを再送しません。接続できない状態をクローズ済みとは扱いません。

Work Item 開始時の CLI/MCP 共通 `usageTracking` は、ホストに依存しない任意の記録方法を案内します。ホストは既存の usage record コマンドまたはツールで、当該 WI に帰属するイベントの計数を渡せます。共有セッションの総計を一つの WI に割り当てません。計数が取れなければ Agent は任意で `agent-estimate` を記録し、証跡に対象範囲を示します。不明な項目は null とし、Outcome では推定を報告値に加算しません。ホストの非公開ログは読み取らず、使用量の欠落で完了を止めません。

後継を作らずに撤回する場合は `work-item withdrawn-review` でアーカイブ済みレビューと現在の head を確認します。撤回の実行には正確な URL、head、理由と、ホストで認証されたレビュー作成者が必要です。ブランチやアーカイブ証跡は削除しません。
