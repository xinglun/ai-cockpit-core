# コマンドの運用手順

[コマンドリファレンス](commands.ja.md)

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

複数の準備済み Work Item を一度にローカルで確認するには、`work-item authorization-manifest initial-plan --repo <repo> --input <request.json>` を使用します。入力は `{"schemaVersion":1,"members":[{"checkout":"<worktree>","workItemId":"<id>"}]}` です。各項目の目的、対象・対象外、操作、宛先、期限を確認し、本人がそのプランを承認した場合にのみ、`work-item authorization-manifest initial-review --repo <repo> --input <review.json>` に `{"schemaVersion":1,"plan":<plan>,"review":{"planDigest":"<digest>","decision":"confirm_review","recordedBy":"<local recorder>","reason":"<reason>"}}` を渡します。

この決定はローカルの記録であり、独立した本人認証ではありません。結果には決定の受領記録と各項目の反映状態が含まれます。同じ条件の未反映項目は元の決定で再開し、worktree や範囲が変わった場合は古い承認を使いません。反映済みの項目は元の caller で通常の CLI と MCP を利用します。別途必要な本人、プロバイダ、複数者の承認は置き換えません。MCP からこの初回のローカル一括決定を記録することはできません。Windows ネイティブでの電源断時の永続性は未検証です。

明示した同一 repository の WI 一覧に対し、`work-item authorization-manifest plan --repo <repo> --input <request.json>` で決定的な読み取り専用 manifest を作ります。同じ manifest を `work-item authorization-manifest review --repo <repo> --manifest <manifest.json> --review <review.json>` で審査します。不変 receipt は判断を束縛し、列挙した各 WI に個別の子 grant を発行します。MCP では `work_item_authorization_manifest_plan` と `work_item_authorization_manifest_review` を使います。

各 member は `work-item authorization-manifest start|check|outcome|inspect|terminate --repo <repo> --input <request.json>` で個別に操作します。`start` と `check` は作業前に quota reservation を追記し、`outcome` は予約済み attempt の結果を記録します。不確定な結果は process、operation receipt、永続状態を inspect するまで再試行できません。retry は正確に同じ内容の check に限られ、先の失敗を保持します。`terminate` は選択した member の子 grant だけを失効します。`work-item authorization-manifest ledger --repo <repo> --manifest-digest <digest> --work-item-id <id>` で追記履歴を確認できます。MCP 対応名は `work_item_authorization_batch_start`、`_check`、`_outcome`、`_inspect`、`_terminate`、`_ledger` です。

各要求は対応する厳格な `TaskAuthorizationBatch*` JSON schema を使います。member、budget、action、caller、target、expiry は manifest に束縛され、判断による member 追加や権限移転はできません。結果は member ごとに独立し、すべての必須 member と check が実際に満たされた場合にのみ集計成功になります。self-declared caller は人間や host の本人認証ではありません。

archive 後は宣言済み残余交付／資源操作だけが可能です。別途有効なネイティブの人間 close 後は、事前認可済み closeout 公開と補助資源整理だけを許し、ソース作業を再開できません。交付完了時は completed を記録し、撤回や期限で停止します。人間 close は別判断です。本 WI はこの機能で自己承認せず、共有 Runtime・外部 B・本番権限を有効化しません。

### 明示的な使用量ソースの取込み

`ai-cockpit work-item usage import --repo <repository> --input <request.json>` と MCP `work_item_usage_import` は同じ厳密な `UsageImportRequest` を使います。schemaVersion 1、repositoryId、workItemId、sourceFormat `openai-response-json-v1`、安全なリポジトリ相対 sourceRef、正確な sourceDigest、role、phase を指定します。actor と configuredModel は任意です。token 数、reportedModel、sourceEventId、保証の上書きは許可しません。

単一の completed Responses オブジェクトを有限ソースとし、ファイル名ではなく応答 ID で呼出を識別します。usage のキャッシュと推論は入力／出力の部分集合で二重加算しません。同一入力の再生は冪等、競合や別 WI は拒否します。バイトとラベルは呼出元の申告で、認証済み計測ではありません。欠けた数は不明のままで、累積 Codex JSONL、未提供のホスト出力、履歴使用量を推測しません。バックグラウンド API、資格情報、会話ディレクトリの読取りは追加しません。close 後の通常記録は禁止し、凍結済み報告を保持します。照会は標準で安全なメタデータと参照のみを返します。
