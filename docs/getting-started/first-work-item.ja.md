---
author: Ray
title: "最初の Work Item"
description: "許可された最初の変更を確認し、証拠と次の操作を担当者に伝えます。"
audience:
  - adopter
  - contributor
status: current
authority: canonical
verificationGate: docs_acceptance
capabilityClaims:
  - cli_lifecycle
---

# 最初の作業項目（Work Item）

**目標：** 許可を得た小さな変更を一つ行い、プロジェクトで合意した確認を実行し、証拠と次に必要な行動を担当者に伝えます。このローカル練習に専用バックエンド、ホスト CI、公開、結果の承認は不要です。ローカルで確認できるのは、実際に調べた範囲だけです。

- **最初の変更を試す：** 接続済みで変更権限のあるリポジトリを使い、[実行するコマンドを所有者に確認](first-calibration.ja.md)します。許可がまだなければ、調査か下書きで止めます。
- **チームに正式導入する：** レビュー方針、セキュリティ、CI は別の[導入設定](adopter-configuration.ja.md)で扱います。初回の練習に混ぜません。
- **作業項目の ID がある：** [同じ作業項目を続けます](#continue-the-same-work-item)。保留や失敗だけを理由に別の項目を作りません。

## 1. 編集の前に作業内容を合意する

作業項目は変更一つとその証拠です。なぜ変えるか、どの最小パスを変えてよいか、対象外、成功の見分け方、所有者が認めた確認コマンドを明確にします。その約束は Runtime が Contract として保存するので、ファイルを手書きする必要はありません。判断を求められた場合に、誰が決められるかも確認します。チームの開発ブランチに紐づく場合は、実在する追跡先を起点とする専用ブランチと作業ツリーを使います。リモートがない場合も[作業ツリーと基点の規則](../reference/work-item-lifecycle-closure.ja.md)に従い、リモートをでっち上げません。以下はすべて同じ作業ツリーを明示します。

判断を待つ間に下書きを残すには、`ai-cockpit work-item new --repo "$repo" --id "$id" --mode code` を使います。これは**未準備のひな形**で、権限を付与しません。下書きが不要なら省略します。必要な事実と判断が揃ったら、**同じ ID と作業ツリー**で正式な開始内容を渡します。準備を開始済みなら開始内容を変えて再実行せず、現在の案内に従って続けます。

以下の変数には実際の合意内容を入れてください。`project_check` は所有者が認めたコマンド全体（引数を含む）、`authority` は実際の権限状態です。変数を設定しても権限は発生しません。

```bash
ai-cockpit start --prepare --repo "$repo" --id "$id" --deliverable repository_work \
  --intent "$intent" --goal "$goal" --scope "$allowed_paths" \
  --out-of-scope "$excluded_paths" --risk "$risk" --authority "$authority" \
  --acceptance "$acceptance" --verification "$project_check" \
  --required-evidence verification
```

記録された作業契約（Contract）、基点、確認コマンドを読みます。別の確認も承認済みなら、その分だけ `--verification` を追加します。プロジェクトの初期調整ではこの宣言は埋まりません。省略すると Rust の既定コマンドが入るか、確認が空になる場合があります。**Runtime が編集前のチェックポイントを記録し、実装を認めるまでは編集しません。** 判断待ちや証拠不足なら次の節へ進みます。終了コード 0 は許可ではありません。

<a id="continue-the-same-work-item"></a>

## 2. 同じ作業項目を続ける：待つ、判断を求める、直す、再開する

まず Runtime の今回の結果を読み、必要なら同じ作業項目を照会します。

```bash
ai-cockpit work-item status --repo "$repo" --id "$id"
```

| 今の状態 | 次の操作 |
| --- | --- |
| 開始準備が保留され、続きの案内がある | ID を維持します。今のレビューで求められた内容だけを補い、事前確認やチェックポイントの案内に従います。`start` を繰り返しません。 |
| `verification_pending` で、人の判断は求められていない | Runtime が現在認めた、宣言済みの証拠だけを集めます。承認を作り出したり完了扱いにしたりしません。 |
| 別の項目が競合する枠や実行を保有している | 待機して保有者の状態を確認します。停止や保有の証拠が不明なら残された証拠を調べます。無条件に再試行したり他者の利用枠を解放したり、包括承認を求めたりしません。無関係な作業は別です。 |
| 人の判断を求められている | 実際の質問、証拠、再開条件を権限者に示します。レビュー要求、信号の色、コマンドの成功は、いずれも承認ではありません。 |
| 合意した変更範囲や確認内容が合わなくなった | 範囲外の編集や未承認の実行前に止まります。変更が認められる場合は同じ ID を維持し、並行枠を保有していれば[停止と正確な利用枠の解放](../reference/parallel-work-items.ja.md)を先に行います。承認済み変更を現在の Contract ダイジェストとともに `work-item amend --request` で記録します。実行履歴や証拠は直接編集せず、新しい事前確認と影響を受けた検証を行います。必要な場合は枠を取り直します。[変更対象と権限](../reference/contract-fields.ja.md)を参照してください。 |
| 失敗した、または操作が反映されたか不明 | 証拠を残し、同じ作業項目の状態や結果を確認します。範囲内で原因を修正し、現在認められた場合だけ失敗した段階から再開します。明示的な復旧を求められたら、現在の証拠に紐づく[復旧判断](../reference/command-workflows.ja.md)を用います。実質的な範囲、権限または基点が変わる場合は、責任者の判断を得てから進み、承継関係のない新規項目で回避しません。 |

エージェントも CLI または MCP の `work_item_status` で正確な ID を調べます。ツールの JSON をそのまま渡さず、人に必要な一つの判断を示します。[エージェントの手順](../reference/agent-workflow.ja.md)と[コマンド・MCP リファレンス](../reference/commands.ja.md)を参照してください。

## 3. 宣言した確認を実行し、結果を見える形で渡す

許可された範囲で変更し、確認対象のソースをローカルでコミットします。材料レビューはそのコミットを読みます。`.ai/` 外にステージ済み・未ステージ・未追跡の変更があると要求を作成できません。生成記録は Runtime に任せます。コミットに対して材料を確認し、事前確認を更新します。

```bash
ai-cockpit work-item material-review plan --repo "$repo" --id "$id"
ai-cockpit preflight --repo "$repo" --contract "$repo/.ai/work-items/active/$id.contract.json"
```

パス、指摘、不明点を確認します。事前確認が `run_verification` を認めたら、`--command` や `--args` を付けずに **Contract の宣言済み確認**を実行します。始めずに計画だけを見るには `--plan-only` を使います。検証結果を読んでから `finish` へ進みます。

```bash
ai-cockpit verify --repo "$repo" --work-item "$id"
```

```bash
ai-cockpit finish --repo "$repo" --id "$id"
ai-cockpit work-item outcome --repo "$repo" --id "$id" --language ja
```

`Outcome: 🟢` / `Outcome: 🟡` / `Outcome: 🔴` を人が見える独立したメッセージとして渡します。MCP なら `work_item_outcome` で表示できます。生の JSON や折り畳まれたツール出力では代用できません。確認した内容、残る不明点、人の対応が必要か、次の操作を伝えます。`finish` に失敗した場合は、元のエラーと保存された結果の両方を残します。緑でも進めるのは現在許された段階までです。**レビュー可能とマージ可能、確認合格と承認・完了は別です。**

## 4. 適切な手順で完了し、人の承認を代行しない

練習は、見える結果と保留中の判断を示した時点で終えられます。通常の変更を引き渡す場合は、許可された時点でのみ `ai-cockpit archive --repo "$repo" --id "$id"` を実行し、アーカイブと[権限者が実際に行った完了判断](../reference/work-item-lifecycle-closure.ja.md#record-authorized-close)をコミットしてから、チーム既存のレビュー付き PR または MR に進みます。例示の承認を写したり、ローカルの確認からマージや片付けを推測したりしません。

リモートがなければ[通常のローカル手順](../reference/work-item-lifecycle-closure.ja.md#通常のローカル手順)、Contract が外部リソースを明示的に紐づけていれば[外部リソースに紐づく手順](../reference/work-item-lifecycle-closure.ja.md#外部リソースに紐づく手順)を使います。順序と証拠は各手順を正とし、唯一の証拠は残します。

[最初の案内](README.ja.md) | [English](first-work-item.md) | [中文](first-work-item.zh-CN.md)
