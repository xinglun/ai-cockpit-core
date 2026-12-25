---
author: Ray
title: Work Item ライフサイクルのクローズ
description: archive、merge、正確な cleanup 後に reviewed Work Item を安全に閉じる。
audience: [adopter, maintainer, reviewer]
status: current
authority: translation
canonical: docs/reference/work-item-lifecycle-closure.md
verificationGate: docs_acceptance
---

# Work Item ライフサイクルのクローズ

[English](work-item-lifecycle-closure.md) · [简体中文](work-item-lifecycle-closure.zh-CN.md) · [日本語](work-item-lifecycle-closure.ja.md)

クローズは `start → preflight → checkpoint → verify → finish → archive` 後の最終 handoff であり、
branch deletion の近道ではありません。外部リソースに紐づく場合は、reviewed PR、正確な Work Item head、archived
Contract/Summary/evidence、provider-side cleanup、同期済み base は identity-bound evidence で
裏付けます。Runtime は receipt と local postcondition を検証しますが、provider deletion を実行したり
provider state を直接照会したりはしません。`ready_on_base` には同期済み base と clean-worktree の
readiness check も必要です。

Runtime は checkpoint または finish を実行する際に、アクティブな Summary の現在の状態を確認します。
状態だけでは操作は許可されません。各操作は必要な認可と証拠を検証してから、次の状態を記録します。

## 通常のローカル手順

外部リソースに紐づかない Work Item も、同じ `attach`、`start`、
`preflight`、`checkpoint`、`verify`、`finish`、`archive`、
`close` を使います。remote が一つもない場合、主 worktree でチェックアウト済みの
commit を持つブランチがローカル基準です。linked worktree は同じ commit から
別ブランチで開始します。条件を満たす単独の主 worktree では、その場で作業できます。同じ commit を指す
クリーンな linked branch は `ready_for_work_item` であり、`ready_on_base` ではありません。
アーカイブを Git にコミットしてから、明示的な人間の close 判断を記録します。
この通常手順に PR、ホスティングサービス、provider finalization receipt は不要です。
明示された hosted evidence の代わりにローカル検証は使用できません。
その証拠が欠落または不明なら、それを要求する操作はブロックされます。

### 既存 remote の開発ブランチ

初回の `ai-cockpit attach --repo <clone>` では、ローカルで確認できる候補が複数ある場合に
端末上で選べます。Enter のみを押すと従来の既定ブランチを明示的に選べます。
非対話の初回アタッチでは候補を表示し、明示的な指定があるまで書き込まずに終了します。
`attach --repo <clone> --list-development-bases` は候補の JSON を読み取り専用で返します。
主 worktree で `attach --repo <clone> --development-base origin:develop` を実行すると、
初回の設定・後からの変更ができます。対象が `main` なら `origin:main` を指定します。
remote とブランチはプロジェクト設定に保存され、指定のない再アタッチでは保持されます。
主 worktree に進行中の Work Item がある場合は、完了後に変更します。
変更によって実行中・アーカイブ済みの Work Item の基準が書き換わることはありません。

選択した追跡 ref を同期し、その正確な commit から専用ブランチと worktree を作って開始します。
開始記録には remote、対象 ref、追跡 ref、リビジョンが残ります。未設定時は従来どおりですが、
明示した対象が不明なら別のブランチに切り替えません。

通常のマージ前に、アーカイブと明示的に記録した人間の close 判断をコミットします。
作業ブランチを push し、チームの既存の MR/PR でレビューを受けて指定の開発ブランチへ
マージします。削除前に、対象とした開発ブランチへの正確なソース head のマージと、
close 記録の反映を確認してください。追跡 ref の同期後、通常マージや fast-forward で
commit が保持されていれば Git の祖先関係で確認できます。squash や rebase で commit ID が
変わる場合、祖先関係がないことは未マージの証明ではなく、内容の一致は MR/PR 承認の
証明でもありません。チームの確定済みマージ記録を確認してください。
既存の Git 手順で対象の remote/ローカル作業ブランチと worktree だけを整理します。
Runtime は push、マージ、削除を実行せず、追跡 ref がないだけでは remote ブランチの削除を
証明できません。`work-item ordinary-cleanup` は、紐づいたローカルブランチと worktree の
削除状況を記録できます。レシートの対象はこのローカル観測に限られます。GitLab MR のレビュー、
マージ、remote ブランチの削除はチームの GitLab 記録で確認してください。

チェックポイントの確定後、バックグラウンドの Runtime は、通常のローカルブランチと worktree がすでに存在しない事実も記録できます。元のクローズ済み WI に記録権限があり、同一のクローズ記録が開発基準へ到達し、両方の対象が存在しないことを Git で確認できる場合に限ります。ロック中・不明・片方のみ不在の場合は成功を記録せず、新しい WI の進行も妨げません。この観測で対象を削除することはありません。
自動記録の出所は `observed_already_absent` とし、従来のレシートは変更しません。

## 外部リソースに紐づく手順

Rule ID: `work-item.resource-finalization`

```text
resource-bound:
verify → finish → push → reviewed PR と hosted checks → merge
→ declared acceptance evidence → archive → synchronize the bound target
→ perform exact provider cleanup under the accepted plan
→ record finalize receipt → finalize-verify → close → clean closure/control context
```

チェックポイントが確定すると、古い Work Item のクリーンアップ再確認を
バックグラウンドへ予約できます。ドラフトや拒否された起票では予約せず、新しい
Work Item の開始は再確認を待ちません。リンクされた worktree は待機しないスキャン
ロックを共有します。ロック中・中断・確認不能の場合は保留のままで、削除は認可されません。

準備付き起票のワーカーは、正確に紐づけられたプロバイダーや remote ref を読み取り専用で
確認できます。CLI の明示的なチェックポイントではローカルの探索と観測だけを予約します。
元の Work Item の権限・同一性・宛先を確認し、新しい起票から権限を引き継ぐことはありません。
認証情報の不足や remote ref が通知されないことは、削除の証明になりません。結果は元の
Work Item のステータスで確認できます。ステータスの読み取りは remote 接続や再試行を行いません。

`work-item finalize-verify` は既定では network query を行わず、保存済みの証拠を再検証します。`--observe-remote` を指定すると独立に束縛された remote branch の Git advertisement を読み取れます。この観測は削除の認可にも証明にもなりません。server が実在する branch を隠す場合もあるため、`not_advertised` は cleanup 完了ではありません。一つの branch だけを束縛する旧 receipt では、独立した remote target を確定できません。

merge と必要な acceptance の後、authorized operator が accepted plan に従って exact cleanup を実行します。
Runtime は branch/worktree を削除しません。`finalize` は観測済み identity-bound receipt を記録し、
`finalize-verify` は close 前にその結果を検証します。receipt の欠落は resource-bound の close を認可しません。repository-bound close は検証成功後にだけ実行します。
`close` は terminal human decision を検証・記録し、Work Item branch/worktree は削除しません。
provider の auto-delete でこの証明を迂回してはいけません。Contract が bind した開発基準を resource finalization 前に同期します。
別の基準が bind されている場合は provider の既定ブランチで代用しません。close 後の cleanup は closure/control context と readiness check に限定します。

`ready_on_base` は呼び出し元 checkout が、Runtime が選んだ同期済みの基準で readiness check を満たした状態です。
`closed_but_current_worktree_detached` は close 済みだが別の検証済み worktree が base を所有する
状態なので、表示された base worktree から継続し、detached checkout を ready と扱いません。


### 削除の権限

権限のある操作者が merge 済み PR、head、作業ツリーの未保存変更、保護条件を確認し、承認済み計画に従って対象を処理します。無断で branch を削除してはいけません。`finalize-plan` は branch、worktree、provider review、merge head、remote、対象基準と計画を固定するだけです。`finalize` は証拠を記録し、`finalize-verify` はその紐づけとローカルの事後条件を検証します。provider 側は委任された証拠を使い、同期済み基準と clean worktree は別に確認します。欠落・不一致・不完全な事実は `unknown` とし、許可しません。

### cleanup だけ残る場合の人の決定

`retained` は cleanup 成功ではありません。検証済みの対応経路（review が merge 済み、branch が存在し、head digest が確定）では、理由と `decisionPath@headDigest` を記録した別個の人の `approved` または `confirmed` を求められます。保留判断には担当、理由、範囲、見直し／期限条件を残します。対応する旧履歴の保留経路は別扱いです。検証・merge・権限は引き続き必須です。保留時のリソースと証拠は保持します。検証済みの未 merge `abandoned` は失敗終了で、merge 成功ではありません。

### Finalization receipt の履歴

Finalization evidence は append-only chain です。canonical `<id>.finalize.json` は不変の chain root であり、後続の provider observation は predecessor digest と sequence を束縛した `<id>.finalize.<digest>.json` に保存されます。archived Contract は `baseRevision` を凍結します。provider PR receipt の `pullRequest.baseRevision` は実際の比較基準を保持し、`contractBaseRevision` のない旧 receipt は Contract base と完全一致しなければなりません。新しい receipt は `contractBaseRevision` を持てますが、その値は不変な Contract base に束縛されます。archive 前の rebase では active Contract の binding と review を更新し、archive 後の rebase は禁止して record を書き換えず fail-closed recovery を行います。`finalize-verify` と `close` は一意な線形 head を要求し、stale predecessor、fork、malformed record、symlink、Contract-base binding の欠落または不一致、identity drift は fail closed になります。pre-merge blocked root は連続する merge observation（`retained`）と cleanup（`deleted`）transition で進みます。canonical governance receipt の commit により PR head が進む場合、最初の unmerged-to-merged observation だけが `governanceAppendRevision` を宣言できます。PR、branch、worktree の各 head は同時に変わり、Git は旧 head が新 head の ancestor であることを証明します。この append 区間には、同一 Work Item の通常 finalization receipt を追加できます。旧形式の post-finalize evidence は、任意の二点セットとしてのみ受理します。bundle の path は `.ai/evidence/<id>/quality-route-post-finalize.json` と `.ai/evidence/<id>/repository-gates-post-finalize.json` に限定されます。受理される各 path は Git の `A`-only change で、tree entry は `100644` regular blob でなければなりません。両 evidence file は固定 schema に従い、archived Contract、PR base、bounded head、route receipt digest、manifest digest、旧形式の profile、および成功した必須ゲートを束縛しなければなりません。現行ルートはこのセットを出力せず、現行の CI 証拠は [CI 証拠の経路](ci-release-evidence.ja.md) に残ります。旧形式のセットは観測結果であり権限を与えません。この区間には finalization receipt の追加が引き続き必要です。セットの一部欠落、別 Work Item または filename、malformed/duplicate-key JSON、binding mismatch、削除、変更、rename、symlink、無関係な変更、非 merge または後続の head drift は拒否されます。archive bytes は書き換えません。cleanup は受理済み head を保持します。

### セッション再開時にホスト統合の引継ぎを確認する

Rule ID: `work-item.hosted-handoff`

ホスト側リソースを明示した検証済みの終了準備状態の Work Item は、通常の PR/MR 統合の前に、元の worktree で確認済み HEAD を登録します。

```text
ai-cockpit work-item hosted-handoff-register --repo <original-worktree> --id <work-item>
```

MCP では同じ Work Item を `work_item_hosted_handoff_register` に渡します。Runtime は未統合のレビューを、検証済みソースと設定済みの統合先に照合します。登録するのはローカルの非公開の手掛かりであり、統合の証跡や権限ではありません。次に準備付きで Work Item を開始すると、未アーカイブでも元の項目を確認します。プラットフォームの統合事実と、追跡先の Git 履歴の着地が一致した場合のみ、既存のアーカイブ手順を案内します。最新のホスト照会ができない場合も、同じバインディングで確認済みの着地は保持し、正確な Git 追跡 ref と再照合します。照会結果は `latestProbe` で別に示します。追跡先が未同期または書き換えられた場合は未確認のままにし、拒否された応答は着地の証明にしません。この処理は統合、閉鎖、削除を実行しません。公開用ソースのみの配布でも、非公開の Work Item は閉じません。

### 明示的なライフサイクル配置の証拠

Rule ID: `work-item.lifecycle-layout`

Schema-v3 の resource finalization は `postMergeSync.lifecycleLayout`（`separate` または `combined`）と `postMergeSync.documentation`（`projected` または `absent`）を使用します。schema-v1/v2 の規則は維持します。`combined` は実際の parent→commit の finish/archive 遷移を束縛し、中間 commit を作りません。Runtime は正規の Summary、Outcome、report、events、archive manifest、verification を一緒に検証します。凍結 report の履歴 active パスは有効です。既存 verification と失敗 attempt は元のバイト列と Runtime identity を保持し、新規 attempt は実行証拠に束縛されます。

元の PR identity は不変です。sync PR は実際の base、head、merge に束縛され、base は source merge を含みます。Runtime は競合のない Git merge 結果を証明し、競合や merge への追加内容を拒否します。merge tree と sync head tree が同一とは仮定しません。sync branch の変更は当該 WI の lifecycle artifact と必要な文書に限定します。

`absent` は文書免除ではなく明示的な証拠です。source head、lifecycle parent、archive、sync base/head、merge に WI ページ、parity 行、文書の active 参照がなく、Contract も欠席を許容する必要があります。履歴 evidence/report の参照は有効です。provider identity、新鮮度、曖昧性の確認、同じ Git common directory の残存 control checkout、cleanup 成功には Retained → Deleted が必要です。保留中の人の判断は上記の別経路です。

### Work Item 管理経路のリリースタグ順序

Rule ID: `work-item.managed-release-tag`

管理対象の tag は merge 後、紐づけ済みの pre-merge receipt を commit してから作成します。Git で記録済み PR head が tag commit の祖先と証明できる場合だけ、source quality は `awaiting_merge_close` を認めます。通常 branch、証明のない tag、不正な receipt は拒否します。tag で close や cleanup を代替できません。公開後は公開版 Runtime で上記のリソース手順を続けます。

### GitLab のソース MR マージ後に記録された検証

検証ホストは、認証済みの呼び出し元と許可された検証試行をレシートに記録できます。
対象はリポジトリ、Work Item、Contract、検証計画、ソースのスナップショット、不変の実行記録です。
終結記録、読み取り専用の再検証、Work Item のクローズ、ホスト上のアーカイブ確認は同じ検証器を使います。
信頼済み公開鍵、失効リストの最小バージョン、最新の署名付き失効リストの期待ダイジェストは、チェックアウト外の信頼済みホストが独立して提供します。

証拠または有効な失効情報がない場合は、信頼済みのチェックポイントを更新するか、既存の権限で安全に再検証します。
元の検証許可は終結やクローズを許可しません。

### リソースの証拠と実際の完了判断を記録する

リソースに紐づく作業では、必要なマージ、アーカイブ、同期を確認した後、承認されたプロバイダーの観測結果を残っている作業ツリーから記録します。完了に進む前にレシートを確認します。この操作は外部リソースを削除しません。

```bash
ai-cockpit work-item finalize --repo "$repo" --id "$id" --input "$provider_receipt"
ai-cockpit work-item finalize-verify --repo "$repo" --id "$id"
```

<a id="record-authorized-close"></a>

どちらの手順でも、Runtime が完了を認め、権限者が実際に判断した場合にだけ以下を使います。変数には本人の回答、現在の証拠、適用される方針を入れます。例や過去の作業項目から転記しません。

```bash
ai-cockpit close --repo "$repo" --id "$id" --human-decision "$actual_decision" \
  --actor "$actual_human_actor" --authority-source "$authority_source" \
  --reason "$actual_reason" --evidence-ref "$current_evidence" --policy-ref "$policy" \
  --decided-at "$actual_decision_time" --resume-condition "$resume_condition"
```

## recovery と歴史境界

欠落、stale、foreign、矛盾した事実は fail closed で retry identity を保持します。provider anomaly
や stacked-PR recovery は別の明示的 receipt を使い、immutable archive を書き換えず、open PR を
merged に変えません。reference source の `make` と Python orchestration は Rust Runtime command
ではありません。Rust は明示的な `--repo` と repository-local evidence で同じ review、archive、
正確な cleanup の意図を保ちます。

### 歴史 archive の quarantine

明示的に承認された `supersede` recovery では、旧版の Task Outcome Markdown など任意の
artifact が archive manifest の digest と一致しなくなった場合でも、immutable な archived
predecessor を close できます。Recovery receipt は `predecessorArchiveManifestDigest` で
archive manifest の正確な bytes を bind しなければなりません。Runtime は artifact や
manifest を書き換えず、close receipt に `historical_low` の
`historicalArchiveIntegrity` を記録し、歴史 Work Item を current green verification ではなく
yellow として投影します。必須の Contract/Summary/Outcome bytes、identity、events、その他の
artifact integrity は引き続き fail closed です。manifest の欠落、foreign、malformed、symlink、
または異なる digest ではこの quarantine path を使用できません。

## successor と historical recovery

blocked な predecessor の Contract、Summary、Outcome、evidence は immutable な
historical record として保持します。作業を引き継ぐ場合は、`work-item recover` の
identity-bound retry/successor receipt を使い、元の決定や証拠を上書きしません。
legacy finalization は read-only の recovery plan/receipt で扱います。

Provider PR が存在しない過去の direct merge では、実在する merge commit、parents、base
revision、repository identity を記録し、historical/low-assurance と明示できます。架空の
PR 番号を補ったり、過去の receipt を書き換えたりしません。共有主 worktree の
`retained` disposition も実際の resource 状態として保持します。

旧版の shared-primary receipt に `historical` field がない場合でも、`finalize-verify` は
`provider=local`、Contract/receipt identity、primary checkout の topology、retained された
clean resource を確認した後だけ、狭い read-only projection を行います。その
`historical_low` 結果は `close` で利用できます。事実が欠落または矛盾する場合は明示的な
recovery plan/receipt が必要で、archive や predecessor bytes の copy/書き換えは行いません。

stacked PR や post-archive の provider anomaly は通常の close の近道ではありません。
別の human-authorized append-only evidence が必要であり、open または検証不能な PR を
merged と扱いません。reference source の Make/Python recovery command は Rust Runtime
command ではありません。
