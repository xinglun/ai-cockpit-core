---
author: AI Cockpit maintainers
title: CI Contract 対応品質ゲート
description: 動的な CI ルートと Rust-native Contract ゲート。
audience:
  - contributor
  - maintainer
  - reviewer
status: current
authority: canonical
lastVerifiedBy: pending-clean-source-verification
---

# CI Contract 対応品質ゲート

AI Cockpit はリソースを意識した品質ルートを使用します。すべての変更で
最も高価な検査を無条件に実行する設計ではありません。

- `light`：ドキュメントだけの変更に対する集中検査
- `standard`：ソース、テスト、workspace 検査を追加
- `strict`：ガバナンス、workflow、release-owned、高リスク、未知の表面で必須

ステージ下限とリスクのエスカレーションは profile を引き上げます。要求された
profile は自動判定を引き上げることだけができ、下げることはできません。
canonical manifest はコマンド一覧を定義し、route receipt は manifest、Git の
base/head、変更パス、Contract のパス/digest、有順序の gate ID を束ねます。

Pull Request 向けにこのワークフローを初めて有効にする前に、信頼済みの
ベースコミットに Rust の `__resolve-work-item` コマンドを含めてください。
CI は固定されたベースからリゾルバーをビルドして確認します。Pull Request
自身が、その検査に使うリゾルバーを提供することはできません。

## Rust の権威と Python shadow

active Contract がある standard/strict の Pull Request では、CI はリポジトリの
コマンドを実行する前に read-only Rust gate を実行します。

```text
Python route/manifest plan
        ↓
Rust Contract gate（権威、.ai を変更しない）
        ↓
Python gate runner と Cargo/static checks（shadow 比較）
```

Rust gate は regular Contract、repository identity、base revision、現在の
snapshot、typed Contract invariant、policy に束ねられた
intent/scenario/operation/stage route、Agent-Risk/preflight 投影を検証します。
安定した receipt digest、decision state、verification tier、evidence assurance
を含む `repository_contract_quality_gate` JSON を出力します。黄色または赤の
結果は非ゼロで終了し、リポジトリコマンドを認可しません。

これは entry gate であり、lifecycle-completion gate ではありません。
`requiredEvidenceClasses` は lifecycle の要件として残りますが、evaluator は
stage-aware に判定します。preflight、checkpoint、verification refresh、
`finish` では、現在の source-verification boundary を認可できる evidence
だけを強制します。後続の release、public-adopter、close、cleanup stage でしか
生成できない evidence は、実際に取得できる `archive`/`close` で検査します。
これにより `finish` が将来の stage の事実に依存することを防ぎます。

entry gate で human preflight review が必要な場合は、Work Item Summary に記録された
canonical preflight decision digest を再利用します。stage 固有の quality projection は
二つ目の review binding を作りませんが、Contract または source snapshot が変われば
review は無効になり fail closed になります。

収束期間中は Python route と runner を残します。hosted shadow 比較で意味の一致を
確認した後の別 batch でのみ、重複した policy を削除します。この gate は参照源の
全 workflow matrix、依存 planner、release-preflight 順序を実装するものではありません。

quality workflow は Pull Request と `main` push で実行し、feature branch の push は Pull Request
workflow のみで検証します。同じ commit に競合する二つの verdict を作らないためです。
push イベントに active Contract が 1 件ある場合、route は `github.event.before` ではなく
Contract に記録された base revision を使います。これにより push 検査は同じ Work Item/PR
base と一致し、重複した誤失敗を防ぎます。review の権威は Pull Request イベントに残ります。

## 実行の収束と transition 境界

Pull Request 実行は workflow/PR の concurrency group を共有し、
`cancel-in-progress` は Pull Request event にだけ設定します。同じ PR の新しい commit
は古い実行を supersede しますが、`main` push と immutable な release workflow はこの
方針で cancel されません。dynamic route は最初の小さな job で計画され、documentation-only
の `light` route では Windows workspace job を省略します。`standard` と `strict` ではこの job を実行します。これはコスト選択であり、選択した profile の必須検査を弱める
ものではありません。

gate 選択の前に active Work Item Summary があれば検査します。`checkpointed` または
`finish_ready` は checkpoint をちょうど 1 件持ち、`finish_ready` は green preflight に
裏付けられていなければなりません。failed、stale、malformed、または不可能な transition
marker は hosted repository gate の開始前に停止します。失敗は
`lifecycle_transition_invalid`、`lifecycle_transition_stale` などの安定した code と限定的な
remediation で示し、未知の状態を許可へ変換しません。

gate runner は command output を捕捉し、fixture が意図的に出す negative diagnostic を
そのまま再表示しません。失敗 report には root code ごとに重複排除した `failureRoots`
（root code、対象 gate ID、remediation）が一件ずつ入り、raw output は二重の失敗数になりません。
成功した repository-gate receipt の schema は維持され、post-finalize evidence として使えます。

ホスト環境の通常の検証コマンドは一件あたり最大 900 秒です。ワークスペースの
パッケージ検証は Cargo グループごとに時間を制限し、Linux CI はゲート全体の
ステップを 180 分で打ち切ります。タイムアウト時はゲート ID と診断を残して
失敗とし、証跡のない依存検証を通過扱いにしません。

workspace package tests が失敗した場合、package receipt は失敗した package、終了コード、上限付きの診断末尾を記録し、gate receipt
にもその事実を引き継ぎます。これにより最初の recovery で具体的な失敗を特定できます。`reference_inventory_mismatch` は canonical
reference-inventory gate 専用であり、無関係な test output に同じ語が現れても root classification は変わりません。

runner report は `executionOrder`、`launchedGateIds`、`reusedGateIds` も束縛します。
preflight error は gate command を一つも起動する前に保存され、各 gate の後に checkpoint
を atomic に保存します。依存先の失敗は、その gate に依存する gate だけをブロックします。中断や失敗の
原因を解消してから、選択した gate を再実行してください。レポートにはチェックポイントと
タイムアウトの診断が残ります。

開発時の影響検証は、対象 gate を Rust の `local-gates` で実行します。束縛された impact plan、
gate の結果、中断時のチェックポイントを保持します。ローカルでは各 gate の既定値は 300 秒です。
ホスト上の開発検証では、既存のジョブ期限内で各 gate に 900 秒の上限を明示します。

adopter project は自身の `.ai/` と Contract を通じて同じ route/transition 境界を継承します。
共有 Runtime と policy manifest は工程外部にあり、Work Item state、Evidence、failure receipt
は repository-local に分離され、本プロジェクトと共有されません。

## ソース中心のスナップショット識別子

リポジトリ・スナップショットの識別子はソース中心かつ Repository Context に束縛される。追跡対象のソースツリーと
`.ai` 以外のワークツリー事実を束縛し、Git の `HEAD`、絶対パス、ガバナンス専用の
`.ai/` コミットは除外する。これにより、検証後に Contract、Summary、Outcome の記録を
通常どおりコミットしても証拠は stale にならず、ソース変更による古い証拠の再利用は
引き続き拒否される。

## Evidence と Release の境界

CI gate は reviewed change に対する source build の検査です。診断用に Runtime
identity を記録しますが、公開 Release artifact ではありません。Release と adopter
acceptance は、immutable な downloaded tag、archive/binary checksum、SBOM/provenance、
公開 artifact harness を引き続き要求します。
CI gate は `.ai/` の Contract、Summary、checkpoint、verification、decision を書き込みません。
これらの可変記録の権威は lifecycle command にあります。

object project でも同じ境界を守ります。共有 Runtime は工程の外部にあり、すべての
request は明示的な `--repo` を持ち、repository Evidence は分離されます。


## 軽量な前提ゲートと有界 Windows 分割

CI `route` は共有 Rust ビルド前に `tests/ci/repository-prechecks/Cargo.toml` の Rust ランチャーを実行します。release入力計画はworkflowソースを最初のresolver build前に検査し、release preflightは正確な不変release-sourceをroute tool build前に検査します。元ソースの既存検査を再利用し、旧ソースに新wrapperを要求しません。hosted宣言コマンドも同じ前提を使用します。canonical manifestは全既存ゲートを維持し、軽量前提とその回帰を追加します。全選択ゲートが推移的に依存し、失敗は依存コマンドをblockし、coverage成功とはしません。source／manifest／route／commandの束縛は維持し、古い／別由来の成功reportを暗黙に再利用しません。

`windows-runtime-suites` は元の十三Rustコマンドを `boundaries` と `repository-library` の隔離二組に分け、`max-parallel: 2`／`fail-fast: false` で各一回実行します。完全repository libと厳格workspace Clippyを保ち、部分テストで置換しません。成功時だけのmarkerはsuite、repository、run／attempt、元source／tested receiptを束縛します。失敗時も診断revisionをuploadします。既存名 `windows-runtime` はmatrix全成功と同一runの二artifact／成功marker一致を確認してから成功します。欠落、失敗、取消、別由来を拒否し、light routeはWindowsをskipします。テスト結果cache、新action、credentialは追加しません。

効果は同等な実CIだけで比較します。同じroute、全command、runner／toolchain、source／native laneでroute、quality、二suite、aggregate、全体wall timeと合計runner timeを記録します。隔離suiteではcompileが重複し得ます。構造上の並列化は実装済みでも、比較可能な承認済みhosted evidenceまでは実測速度／cost効果は未測量です。実装runと文書だけのcloseout runを同じbaselineにしません。

## ホスト型 Work Item のブートストラップ

このソース配布物には、信頼できるホスト型 caller provider は含まれていません。
active Work Item route では Contract の
`governanceProfile.taskAuthorization` ポリシーと Runtime capability
`bounded-task-authorization` を確認した後、この配布物に認証済み caller provider が
統合されていないため `task_authorization_bootstrap_blocked` で停止します。保護対象の
verifier は起動しません。新しいリポジトリでこの経路を有効にする前に、maintainer が
ポリシーを設定し、独立して信頼できる caller source を統合する必要があります。CI の
表示名、会話テキスト、生成 caller ファイルは認可の証拠ではありません。

既定ブランチを対象とする active Contract 付きの PR では、ジョブが認可され、
同じジョブの新鮮な検証 receipt が生成された後、Rust のリポジトリゲートが対応する
Contract ゲートレポートとテスト済みのマージ checkout を使って文書ガバナンスを確認します。
active Contract と Summary は PR のソースと一致する必要があります。ガバナンスの
確認対象パスに許される生成差分は、そのジョブで検証済みの receipt のみです。

## 任意の cognitive-benefit corpus

ソース配布物には過去の Work Item selector を埋め込みません。任意の履歴評価は、明示的な
`.ai/evaluation/cognitive-benefit-cases.json` を読みます。schema version は `1` で、次の各 task
に `workItemId` が一つずつ必要です: `normal-completion`、
`verified-pending-human-decision`、`scope-exceeded`、
`evidence-expired-or-identity-mismatch`、`test-weakening-signal`、
`unverified-scope`、`historical-closed-task`。選択した ID は一意で、`WI-` 形式を使います。
selector file がなければ、任意の corpus は unavailable となり coverage は主張しません。
有効で完全な selector file があっても、選択された archive がすべて存在しない場合は同じ
unavailable／coverage なしの結果です。部分的、形式不正、安全でない、または読み取れない選択、
あるいは必須 archive の一部だけがある corpus は gate を失敗させます。Rust の
cognitive-benefit 評価を直接実行する場合は有効な selector file が必要です。古いソース定数から
corpus を推測することはありません。
