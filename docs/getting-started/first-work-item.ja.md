---
author: AI Cockpit maintainers
title: "最初の Work Item"
description: "Authorized Contract から reviewed close までの完全な Runtime-native route。"
audience:
  - adopter
  - contributor
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
capabilityClaims:
  - cli_lifecycle
---

# 最初の Work Item

一つの Work Item で範囲を定めた一つの変更を扱います。remote があるチームでは、
主 worktree を attach するときに、実在する追跡済みの開発ブランチを選びます。
例は `origin:main`、`origin:master`、`origin:develop` です。
`ai-cockpit attach --repo <clone> --list-development-bases` で候補を確認し、
`ai-cockpit attach --repo <clone> --development-base origin:develop` などで指定します。
選択した追跡 ref を同期し、その正確な commit から専用ブランチと worktree を作成します。
attach の既定動作と remote がない場合は、[Work Item のライフサイクル完了](../reference/work-item-lifecycle-closure.ja.md)を参照してください。
リポジトリを対象とするコマンドでは `--repo` を明示します。

この手順は通常の変更を対象にしています。Contract が外部リソースに明示的に
紐づいている場合は、[外部リソースに紐づく手順](../reference/work-item-lifecycle-closure.ja.md#外部リソースに紐づく手順)
に従って merge、受け入れ、archive、close の順序を確認します。

## Contract を準備して変更を検証する

実際の人による承認、作業範囲、受け入れ条件を指定します。`start --prepare` は Contract
を記録して preflight を実行し、人の判断が不要な場合に checkpoint を作成します。

```bash
repo=/path/to/task-worktree
id=WI-990001-example
ai-cockpit start --prepare --repo "$repo" --id "$id" \
  --intent "Bounded example change を行う。" --goal "Reviewed example を届ける。" \
  --scope 'docs/**' --out-of-scope 'src/**' --risk normal --authority authorized \
  --acceptance "Example と declared check が pass する。" --required-evidence verification
```

生成された Contract の対象、作業範囲、除外範囲、受け入れ条件、検証、実行権限を
確認します。基準となる commit と、開発ブランチを選んだ場合は固定された remote と
ref も確認します。生成された Summary、証拠、Outcome、archive、判断の記録は Runtime が管理します。

checkpoint の後でスコープ内の変更を行い、検証するソースファイルをローカルにコミットします。材料レビューはコミット済みのファイルを読みます。`.ai/` の外にステージ済み、未ステージ、または未追跡の変更が残っていると、レビュー要求を作成できません。生成された Work Item の記録は Runtime が管理します。次のコマンドで対象を確認し、このコミットに対する preflight を更新します。

```bash
ai-cockpit work-item material-review plan --repo "$repo" --id "$id"
ai-cockpit preflight --repo "$repo" --contract "$repo/.ai/work-items/active/$id.contract.json"
```

読み取り専用の計画でパス、検出事項、未確定事項を確認します。現在の preflight が `run_verification` を許可した場合に限り、宣言した検証を実行します。判断が必要な場合はそこで止まり、Runtime の案内に従ってください。

```bash
ai-cockpit verify --repo "$repo" --work-item "$id" --command cargo --args test,--workspace --workers 1
ai-cockpit finish --repo "$repo" --id "$id"
```

Contract に記載されたプロジェクトのコマンドを使います。Cargo は一例です。
範囲が明確で、実際の変更と基本チェックが揃ったらレビューできます。merge には、必要な検証、
実行権限、最新の証拠が揃っていることが必要です。Draft PR や MR はレビューの場です。
検証、チームによる merge の承認、Runtime での完了判断はそれぞれの証拠で確認します。

Preflight が人間の判断を要求した場合だけ Runtime review を示してその判断を求めます。
`verification_pending` は declared evidence の収集にだけ進め、残る unknown は Runtime が保持します。

## Visible Outcome を届ける

人向け handoff を独立した visible message として render します。

```bash
AI_COCKPIT_LANGUAGE=ja ai-cockpit work-item outcome --repo "$repo" --id "$id"
```

Handoff は `Outcome: 🟢`、`Outcome: 🟡`、または `Outcome: 🔴` で始まり、status、unknown、
evidence、human decision、next action を含みます。Current green Outcome だけが進めます。
JSON lookup や folded tool result は handoff ではありません。

## 通常の変更を archive して届ける

```bash
ai-cockpit archive --repo "$repo" --id "$id"
```

1. archive 一式をローカルで commit します。Runtime が close を許可し、権限のある人が
   明示的に判断したら、[完了判断を記録](#人による完了判断を記録する)し、生成された記録を
   push 前に commit します。
2. remote があるチームでは、作業ブランチを push し、チーム既存のレビュー付き PR または MR で
   選択した開発ブランチに merge します。チームが定めたチェックを通し、明示された hosted 証拠は該当する hosted
   チェックで取得します。remote がない場合は
   [通常のローカル手順](../reference/work-item-lifecycle-closure.ja.md#通常のローカル手順)を参照してください。
3. 作業ブランチの正確な head が意図した対象に merge され、archive と完了判断の記録が
   対象に届いたことを確認します。squash や rebase では、チームが確認した merge 記録を使います。
   対象を同期した後、チームの Git 手順に従い、該当する worktree とローカルおよび remote の
   作業ブランチだけを片付けます。merge が未確認の場合や、証拠の唯一のコピーがある場合は
   worktree を保持します。片付け後は残っている checkout をコマンドの対象にします。

## 明示的に紐づけた外部リソースを完了する

[外部リソースに紐づく手順と証拠の要件](../reference/work-item-lifecycle-closure.ja.md#外部リソースに紐づく手順)
に従います。必要な merge と受け入れを終えたら、定められた順序で archive と基準ブランチの同期を行い、
合意済みの計画で指定リソースを片付けます。必要な証拠を取得できるまでブランチを保持します。
残っている checkout から、対象の識別情報に紐づいた観測を記録し、終端の証拠を検証してから
完了判断を記録します。

```bash
repo=/path/to/synchronized-surviving-checkout
ai-cockpit work-item finalize --repo "$repo" --id "$id" --input /path/to/provider-receipt.json
ai-cockpit work-item finalize-verify --repo "$repo" --id "$id"
```

## 人による完了判断を記録する

上の該当する手順で、close を記録する時点を確認します。実際の判断者、適用されるポリシー、
理由、現在の証拠、判断時刻を入力します。以下は明示的に承認した場合の例です。

```bash
decision_time=$(date -u +%Y-%m-%dT%H:%M:%SZ)
ai-cockpit close --repo "$repo" --id "$id" --human-decision approved --actor human:repository-owner --authority-source repository-review-policy --reason "レビューした作業範囲と最新の証拠に基づいて完了を承認した。" --evidence-ref ".ai/evidence/WI-990001-example.verification.json" --policy-ref "repository-review-policy" --decided-at "$decision_time" --resume-condition none
```

## 完了時の証拠の読み方

検証と人による完了判断はそれぞれの記録を確認します。外部リソースに紐づく作業では
provider の finalization 記録も確認します。失敗した遷移や未確認の遷移は完了扱いにせず、
証拠と再開条件を残します。既存の記録はそのまま保ち、宣言のない利用者向けの便益は未確認のままにします。

[Standard adoption guide](standard-adoption-guide.ja.md) | [English](first-work-item.md) | [中文](first-work-item.zh-CN.md)
