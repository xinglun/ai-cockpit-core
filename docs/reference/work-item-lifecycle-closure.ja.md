---
author: AI Cockpit maintainers
title: Work Item ライフサイクルのクローズ
description: archive、merge、正確な cleanup 後に reviewed Work Item を安全に閉じる。
audience: [adopter, maintainer, reviewer]
status: implemented
authority: translation
canonical: docs/reference/work-item-lifecycle-closure.md
lastVerifiedBy: documentation-acceptance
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

準備付き起票の成功時に、通常のローカルブランチと worktree がすでに存在しない事実も記録できます。元のクローズ済み WI に記録権限があり、同一のクローズ記録が開発基準へ到達し、両方の対象が存在しないことを Git で確認できる場合に限ります。ロック中・不明・片方のみ不在の場合は成功を記録せず、新しい WI の進行も妨げません。この観測で対象を削除することはありません。
自動記録の出所は `observed_already_absent` とし、従来のレシートは変更しません。

## 外部リソースに紐づく手順

```text
resource-bound:
verify → finish → push → reviewed PR と hosted checks → merge
→ declared acceptance evidence → archive → synchronize the bound target
→ perform exact provider cleanup under the accepted plan
→ record finalize receipt → finalize-verify → close → clean closure/control context
```

準備付きの起票で `cleanupRecheck.items[].localObservationReason` が
`awaiting_retained_receipt` の場合は、元の Work Item に紐づく最初の `Retained`
レシートが未記録です。`local_binding_blocked` の場合は、ローカルで紐づけを確認できません。
いずれも対象 Work Item のリモートには問い合わせておらず、自動 close や削除も行いません。
元の Work Item のステータスを確認し、現時点で提示されたネイティブ操作だけを、操作ごとの権限確認に従って実行します。

merge と必要な acceptance の後、authorized operator が accepted plan に従って exact cleanup を実行します。
Runtime は branch/worktree を削除しません。`finalize` は観測済み identity-bound receipt を記録し、
`finalize-verify` は close 前にその結果を検証します。retained resource や receipt の欠落は
resource-bound の新規 close を認可しません。repository-bound close は検証成功後にだけ実行します。
`close` は terminal human decision を検証・記録し、Work Item branch/worktree は削除しません。
provider の auto-delete でこの証明を迂回してはいけません。Contract が bind した開発基準を resource finalization 前に同期します。
別の基準が bind されている場合は provider の既定ブランチで代用しません。close 後の cleanup は closure/control context と readiness check に限定します。

`ready_on_base` は呼び出し元 checkout が、Runtime が選んだ同期済みの基準で readiness check を満たした状態です。
`closed_but_current_worktree_detached` は close 済みだが別の検証済み worktree が base を所有する
状態なので、表示された base worktree から継続し、detached checkout を ready と扱いません。


### GitLab のソース MR マージ後に記録された検証

検証ホストは、認証済みの呼び出し元と許可された検証試行をレシートに記録できます。
対象はリポジトリ、Work Item、Contract、検証計画、ソースのスナップショット、不変の実行記録です。
終結記録、読み取り専用の再検証、Work Item のクローズ、ホスト上のアーカイブ確認は同じ検証器を使います。
信頼済み公開鍵、失効リストの最小バージョン、最新の署名付き失効リストの期待ダイジェストは、チェックアウト外の信頼済みホストが独立して提供します。

証拠または有効な失効情報がない場合は、信頼済みのチェックポイントを更新するか、既存の権限で安全に再検証します。
元の検証許可は終結やクローズを許可しません。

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
