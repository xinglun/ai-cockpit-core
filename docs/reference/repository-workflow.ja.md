---
author: Ray
title: リポジトリワークフロー
description: Work Item、レビュー、アーカイブ、クリーンアップの repository-scoped 手順。
audience:
  - adopter
  - contributor
  - maintainer
status: current
authority: translation
canonical: docs/reference/repository-workflow.md
verificationGate: docs_acceptance
capabilityClaims:
  - repository_workflow
---

# リポジトリワークフロー

[English](repository-workflow.md) · [简体中文](repository-workflow.zh-CN.md) · [日本語](repository-workflow.ja.md)

AI Cockpit は、限定された変更ごとに 1 Work Item、1 専用 branch/worktree、1 件のレビュー済み Pull Request を使います。マシン上の Runtime は共有できますが、Contract、evidence、repository identity は request-scoped です。

## 開始からレビューまで

Agent は `start --prepare --deliverable repository_work --source <reference>` により、source の追記と
preflight の保存を一度に行えます。blocker または人の確認境界がない場合に限り、
before-edit checkpoint を 1 回だけ作成します。review-required または blocked
なら編集前に停止します。yellow の verification-pending は検証合格を意味しません。
MCP `work_item_start` も同じ動作です。

起項前に成果物を指定します。このリポジトリ内の変更には `--deliverable repository_work`、宣言済みのプロジェクト操作には `--deliverable project_operation:<id>` を使います。MCP の `deliverable` にも同じ値を渡します。操作が未対応または確認できない場合は Work Item を作らず、別の成果物に置き換えません。参照資料は判断材料であり、権限を与えるものではありません。 プロジェクト操作には、対象リポジトリと現在のソースに対応する能力の割り当てが必要です。宣言がない、または古い場合は未確認であり、承認ではありません。成果物の受付は操作権限を付与しません。実行時は、その操作に必要な権限とホストの対応を別に確認します。

1. Runtime が認める開発基点を使います。設定済みの基点を優先し、ローカルの正確な追跡コミットに解決できない場合は別のブランチに切り替えません。未設定なら一意に特定できる基点を使います。remote も追跡 ref も存在しない場合に限り、主 worktree のコミット済みの名前付きブランチを基点にできます。開始時に fetch は行いません。詳しくは[作業項目のライフサイクル完了](work-item-lifecycle-closure.ja.md)を参照してください。
2. そのリビジョンから専用の linked worktree と作業ブランチを作成します。ローカル専用の主 worktree で作業できる条件を満たす場合は、そのまま作業できます。
3. 明示的な scope、out-of-scope、authority、acceptance、required evidence を指定して `ai-cockpit start --repo <worktree> --deliverable repository_work --id <id> --intent <text> --goal <text>` を実行します。
4. preflight と checkpoint を実行します。yellow/red は人のレビュー条件であり、編集・完了の許可ではありません。
5. 宣言した scope だけを変更し、同じ `--repo` と明示的な argv で verify を記録してから `finish`、`archive` を実行します。
6. ホスト上のレビューを使う場合は、紐づけた統合先に対してチームの PR/MR 手順に従い、必須チェックを待ちます。必要なレビューをローカルマージで代用しません。

### Finalization context は条件付き

`resourceContext` は optional です。`start` は外部 provider、Pull Request、release
resource の context を推測して作成しません。そのような resource がない Work Item は、
provider finalization evidence なしで通常の `finish → archive → close` lifecycle を
使えます。Contract が provider、Pull Request、branch/worktree resource、または別の
external resource を宣言する場合は、verification/終端 step の前に明示的な
`work-item finalize-plan` で束縛します。`pending` と `pending:<stable-reference>` は
引き続き provisional sentinel であり、`finish` や `archive` を認可できません。

有効な archive が resource binding より先に作成された場合、Runtime-aware
`finalize-plan` entrypoint は `.ai/decisions/` に、正確な Contract と archive manifest
digest に束縛した resource handoff を一つだけ追加できます。元の archive Contract と
manifest は変更せず、同じ context の再実行は idempotent です。これは Contract を置換せず、
successor を作らず、provider cleanup を認可しません。`finalize`、`finalize-verify`、
`close` は引き続き独立した gate です。

## Repository 全体の serial 境界

Runtime は新しい Contract を書く前に、現在の checkout にある active と archive の Contract を読み、そこに記録された未処理の worktree と branch の紐づけを取得します。Git worktree の一覧も取得しますが、他の checkout の Contract を読むことを意味しません。現在の worktree または branch が別の Work Item に記録された紐づけと競合すると既存の開始チェックが判定した場合、新しい Work Item は停止します。記録された紐づけ（過去のものを含む）は、それだけではリソースが実際に使用中である証明になりません。このような紐づけがない active な Work Item は警告となり、この説明の根拠である合成 CLI 実行では無関係な Work Item を停止しませんでした。その他の既存の開始チェックは引き続き適用されます。
replacement が predecessor を暗黙に終了させることはありません。明示的な recovery/supersede decision を記録し、predecessor の bytes を保全します。MCP、remote を持つ repository、checkpoint 後の段階は未検証です。

## Merge、close、cleanup

Contract が external resource を宣言するかどうかで順序が変わります。

```text
resource-bound:
認められた基点 → 作業ブランチ/worktree → start
→ finalize-plan → preflight → before-edit checkpoint → 実装 → verify → finish
→ レビュー済み PR → merge
→ Contract が宣言した hosted、candidate、release、public-artifact evidence（該当する場合）
→ archive → synchronize the bound target → perform exact provider cleanup under the accepted plan
→ record finalize receipt → finalize-verify → close
→ clean closure/control context

no external resource:
認められた基点 → 作業ブランチ/worktree → start
→ preflight → before-edit checkpoint → 実装 → verify → finish → archive → close
→ 必要に応じて PR/MR のレビューとマージ
→ 必要に応じて紐づけた基点を同期し、対象の作業ブランチ/worktree を整理
```

resource-bound の場合、PR merge 前に branch を削除せず、provider の自動削除で finalization を
迂回しません。merge と必要な acceptance の後、authorized operator が exact plan に従って cleanup を
実行します。`finalize` は観測済み identity-bound receipt を記録するだけで、Runtime は branch/worktree を
削除しません。`finalize-verify` は receipt を close 前に検証します。`close` は terminal decision を記録し、
resource を削除しません。close 後の cleanup は closure/control context のみです。
外部リソースがない場合は先に close します。該当する場合は、レビュー済みの統合を確認し、紐づけた基点を同期してから対象の作業ブランチ/worktree を整理します。その結果を
`ai-cockpit work-item ordinary-cleanup --repo <repository> --id <work-item>` で記録してから
`ready_on_base` を宣言します。structured human decision、archive
evidence、該当する場合は紐づけた基点の同期、clean worktree が必要です。`finish` は source
verification readiness だけを確立します。Contract が後続の hosted、candidate、release、
public-artifact evidence を宣言する場合、その段階を archive の前に完了させます。resource-bound
Work Item にはさらに merge 済み PR identity と削除済み finalization receipt が必要です。
検証済みの歴史 shared-worktree または direct-merge receipt は、`historical_low` assurance、
明示的な human authority、repository に束縛された Git facts がある場合だけ狭い `retained`
例外を使えます。新しい Work Item には適用されず、歴史 evidence を昇格させません。失敗した
postcondition は可視のまま fail closed になります。

close の直後に文書投影を同期します。

```sh
cargo run --locked --offline -p cockpit-repository --bin cockpit-promotion-evidence-input -- <repository> --check-all
```

check が stale を示した場合は、狭い範囲の documentation-promotion Work Item を作成して helper を実行し、`ready_on_base` を主張する前に再確認します。helper は reader-facing status/parity だけを更新し、Contract、evidence、archive、decision の履歴を書き換えません。

documentation-promotion Work Item が自分の三言語ページと三つの parity ledger を含む正確な docs-only scope を宣言する場合、それは有界な self-projection の終端境界です。その Work Item を close した後も `--check-all` は不変の terminal evidence を検証しますが、自身の pre-archive `In progress → verified close 後 Implemented` projection を受理し、これを書き換えるだけの successor は作成しません。混在、wildcard、または不正な scope にはこの例外を適用せず、fail closed のままです。

## Recovery と adoption

Recovery は append-only で identity-bound です。snapshot の変更、stale receipt、provider conflict は retry、successor、supersede decision として記録します。後続を green にするために古い evidence を編集しません。Install、upgrade、adapter setup、歴史 finalization recovery は独立した repository operation であり、必要に応じて immutable public Release を使います。`work-item finalize-recovery --repo <path> --id <id> --input <receipt.json>` は immutable な旧 finalization の唯一の互換 path です。predecessor digest、repository/Work Item/Contract base、current Runtime、actor、authority、reason、timestamp を bind しますが predecessor は編集しません。process-wide な current project を選ぶ command や、provider-global Agent/MCP 設定を変更する command はありません。

新しい Runtime が作成する successor には、正確な predecessor Work Item、Contract digest、recovery path、repository binding が必要です。これらの Contract field が存在する前に作成された historical successor については、recovery receipt 自体が predecessor と successor を bind し、successor に検証済み archive、strict verification evidence、confirmed close decision が揃っている場合にだけ狭い互換経路を許可します。新しい append-only recovery receipt には `successorBindingMode: legacy_terminal_evidence` を記録します。欠落、foreign、stale、malformed、symlink、または不完全な evidence は `recovery_decision_invalid` のまま拒否され、transition を認可しません。この互換 projection は未完了 successor を green にせず、predecessor bytes も書き換えません。

entry gate の recovery 例外は一つだけです。active successor の Contract が predecessor を
明示していても、Runtime が repository-bound で唯一の recovery receipt を検証できた場合に
限ります。その receipt は predecessor との関係を認可できます。別の manifest 検証済み
historical scope は、決定的な filename suffix の証明で candidate scope と disjoint だと
示せる場合だけ skip できます。通常の Work Item は scope relation が unknown なら従来通り
fail closed です。missing、malformed、foreign、stale、symlink、digest mismatch の evidence
はこの例外を取得できません。

1 つの predecessor に選択済み successor lineage は 1 つだけです。有効な
`successor` receipt が存在する状態で別の Work Item を指す `successor` decision
を追加すると、Runtime は安定した境界
`recovery_decision_invalid:competing_successor` で fail closed します。既存の
lineage を継続するか、明示的に `supersede` を記録してください。複数の successor
をファイル名から人が推測する状態を残さず、predecessor の bytes を書き換えずに
recovery graph と終端 decision の監査可能性を保ちます。

review 済みの修正が archived Contract を正当に変更した場合は、`work-item
revalidate-archived` で `contract_amendment_revalidation` successor decision を記録します。
現在の archive manifest と Contract digest を bind しつつ、歴史的 Contract と verification
evidence digest を保持し、`not_ready` successor scaffold を作成します。predecessor は
successor が verified、finalized、human-confirmed close の terminal record に到達するまで
pending のままです。predecessor bytes は書き換えず、invalid な historical evidence から
successor を作成することもできません。

archived predecessor に、対象の binding が未完了だった古い successor 試行、または
古い `legacy_terminal_evidence` marker と、より新しい strict predecessor-bound successor
Contract の衝突が残っている場合でも、より新しく有効な `supersede` receipt がその歴史的
残留を解決できます。Runtime は、その receipt が有効で記録時刻の順序で勝つ場合に限り
古い記録を historical として扱います。この例外は決定的な legacy-marker compatibility
error だけを認識します。malformed、foreign、改ざん、または新しいが無効な記録は引き続き
fail closed です。Contract、Summary、Outcome、Events、Evidence、recovery receipt の
bytes は書き換えません。

Repository readiness も同じ境界を entry gate に適用します。archived predecessor は、
recovery receipt が有効で、選択された successor が archived になり、manifest 検証済みで
repository-bound の Contract/Summary、verified Outcome、confirmed close decision を
揃えるまで `pending close` のままです。missing、stale、foreign、malformed、symlink、
または未 close の successor は blocker を抑制しません。これにより、完了した recovery
lineage が repository 全体を不要に deadlock させず、証明されていない successor が
historical debt を隠すことも防ぎます。

これは Rust-native な semantic workflow です。参照 source の `make` command、Python module、generated history は比較材料であり、本 repository の command や Runtime authority ではありません。
