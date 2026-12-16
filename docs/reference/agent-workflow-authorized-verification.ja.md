---
author: Ray
title: "限定認可と管理された検証"
description: "タスク認可で許される範囲を確認し、失効した承認を使わずに検証を進める。"
audience:
  - adopter
  - contributor
  - maintainer
status: current
authority: canonical
verificationGate: docs_acceptance
---

# 限定認可と管理された検証

[元の手順と経路](agent-workflow.ja.md) · [English](agent-workflow-authorized-verification.md) · [简体中文](agent-workflow-authorized-verification.zh-CN.md)

## 判断とシナリオの証拠

- 人は repository-local の `decisionEvidence` projection だけを使って、この限定された review を記録できます。
  strict receipt は `decisionId`、Work Item、repository、Contract digest、preflight decision digest、
  snapshot digest、actor、timestamp、reason を bind します。有効な receipt は checkpoint transition
  だけを許可し、test、scenario、verification、release の完了を証明しません。欠落、stale、foreign、
  malformed、symlink の receipt は停止したままです。

- 実装後にしか実行できない high-risk の必須 scenario は、Contract の `scenarioCoverage` で
  `unverified` のままにできますが、空でない `expected`（または `expectedResult`）と具体的な
  `verificationPlan` の両方が必要です。これは実装計画の evidence であり完了 evidence ではありません。
  Summary scenario guard と `finish` は引き続き実行済み evidence を要求します。

## 範囲を限定したタスク認可

Rule ID: `authorization.bounded-task`

完全なネイティブ `governanceProfile.taskAuthorization` を明示して選択します。従来モードと strict モードは変更しません。CLI `start --deliverable repository_work --task-authorization <policy.json>` または MCP `work_item_start.taskAuthorization` で型付き宣言を保存します。新しい所有者判断が必要な場合は staged 起項（MCP `prepare:false`、CLI は `--prepare` を省略）でシナリオ・コマンド・入力参照を先に保存し、その後 preflight、実際のレビュー、checkpoint を行います。MCP の既存既定値 `prepare:true` は互換です。

ポリシーは `schemaVersion:1`、明示的な `agentActor`、`authoritySource`、有限の `allowedActions` とその部分集合 `closeoutActions`、任意の RFC3339 `expiresAt` を含みます。公開操作には `publicTarget` の `provider`、`repository`、`baseBranch` が必要です。ネイティブ所有者判断は repository・WI・目標・ファイル・操作・検証基準を束縛します。caller ファイルや actor 文字列は人間／外部の本人認証ではなく、ホストや provider の権限を与えません。

対応操作は型付き caller（`schemaVersion`、`actor`、`authoritySource`、`assurance:"self_declared"`）を CLI `--task-caller <caller.json>` または MCP `taskCaller` で渡します。Runtime は同じ WI ロック内で再確認し、検証の実プロセス起動とキャッシュ変化時の再実行にも適用します。caller のない呼出しは設定済み actor を継承しません。未対応の Task モード旧 closeout 登録は明示的に拒否します。資源対象は現在、所有者が認めた repository/base に一致する GitHub PR URL に限定し、新しい資源は archive 後に元の Contract を変更せず束縛します。

セッション再開では単一 WI の CLI `work-item status --json --authorization-request <request.json>` または MCP `work_item_status.authorizationRequest` を利用します。要求は `schemaVersion:1`、`caller`、`action`、正確な相対 `paths`、任意の `publicTarget` を含み、全 WI 問合せとは併用できません。応答は認可・証拠の新鮮度・現在の操作准入・`nextAction`（継続、再検証、現在の gate 解決、個別操作の入力・段階確認（`check_operation_boundary`）、host 境界確認、停止）を分離します。問合せ結果は再利用可能な許可証ではありません。範囲内の通常 commit は認可を維持しますが、証拠は再検証が必要になり得ます。範囲・権限・目標・受入基準やコマンド変更は既存の所有者／限定的な機械レビュー規則に従います。

認可は交付完了・撤回・期限の最初の事象で終了します。controls の `taskAuthorizationTermination` に `schemaVersion:1`、現在の `grantId`、`decision:"withdrawn"` または `"completed"`、明示 caller、reason を記録します。不変の記録は冪等で、権限を狭めるだけであり、認可復活や業務成功を作りません。各境界で期限を確認し、残り時間が不変の宣言済み予算より短い場合は子プロセスを開始しません。実行中の操作は安全な境界で観測し、盲目的にロールバックしません。

archive 後は宣言済み残余交付／資源操作だけが可能です。別途有効なネイティブの人間 close 後は、事前認可済み closeout 公開と補助資源整理だけを許し、ソース作業を再開できません。交付完了時は completed を記録し、撤回や期限で停止します。人間 close は別判断です。この機能は明示的に選択するもので、自己承認、共有 Runtime の置換、外部や本番への権限付与は行いません。

Contract の `scope` には正確なパス、`src/**` のような対応済みディレクトリ接頭辞、または固定ディレクトリ下のファイル名コンポーネント内の `*` を指定できます。`*` は `/` をまたぎません。authorization request の `paths` は引き続き正確な相対パスです。Runtime は具体的なパスの membership と pattern 同士の overlap を分けて判定します。危険な形式や未対応形式は unknown のままで認可しません。`outOfScope` に一致する場合、または非該当を確認できない場合も拒否します。同じ WI の digest receipt は限定された filename pattern で扱えるため、digest ごとに scope を追加する必要はありません。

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

`gatePreparationAdvisory` が表示されたら、理由と次の操作を確認します。ゲート情報の欠落・読み取り不能・不整合は合格ではありません。独立した作業は続け、信頼できるマニフェストを復元するか、対応するランタイムを使って、同じ作業項目を再確認します。未審査のマニフェストにあるコマンドは実行しません。

文書のスコープは編集許可であり、作業項目台帳への登録を意味しません。文書を含む広いパターンだけでは登録は不要です。台帳の具体的なファイル、明示的なポリシー、既存の登録には従来の検査が適用されます。ソースのみを配布する場合は、プッシュ前に候補コミットのクリーンなチェックアウトで検査し、ローカルの作業項目や証跡をコピーして検査を通してはいけません。

```text
ai-cockpit __governance-integrity-source-only --repo . --report target/governance-integrity-report.json
```

検証証跡の `status` は準備の案内です。`pending_generation` は使用できる検証証跡がまだないことを示し、実行中であるとの断定ではありません。`ready` は現在の Contract、ソース状態と Runtime に対する既存の検証証跡チェックを通った場合にのみ表示します。`stale`、`contradictory`、`unknown` は証跡を利用できない状態です。検証後に次の安全な操作が `finish` なら、preflight をやり直すのではなく、`work-item status --json` の `verification` と `evidenceFreshness` を確認します。最終ゲートは別に判定します。
