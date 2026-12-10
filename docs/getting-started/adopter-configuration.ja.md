---
author: AI Cockpit maintainers
title: "Adopter configuration"
description: "Adoption 前に repository owner が決める review、security、recovery、profile、CI。"
audience:
  - adopter
  - security
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
capabilityClaims:
  - adopter_onboarding
---

# Adopter configuration

AI Cockpit は repository-local governance mechanism を提供しますが、adopter の人、provider
identity、security contact、organization policy は選びません。独立した reviewed Work Item
で次を完了します。

- チームが選んだ開発ブランチを保護し、その対象にリポジトリ承認済みのレビューポリシーを適用する。
  attach 時の選択と未選択時の既定動作は[開発ブランチの選択](../reference/work-item-lifecycle-closure.ja.md#既存-remote-の開発ブランチ)を参照する。
- CODEOWNERS または同等の provider rule に実際の owner を設定する。
- `SECURITY.md` に private vulnerability reporting route、supported version、response expectation、
  disclosure policy を記載する。
- recovery/incident owner と安全な stop/resume route を決める。
- project quality command と coverage boundary を確認する。
- hosted CI で repository-owned gate を実行して provider evidence を保持し、Work Item record に
  secret を置かない。
- identity、approval、signing、provenance、retention の外部 claim を明記する。

Runtime facts は repository inspection に使いますが、provider proof ではありません。

```bash
repo=/path/to/repository
ai-cockpit status --repo "$repo"
ai-cockpit doctor --repo "$repo"
ai-cockpit agent doctor --repo "$repo" --json
```

Local result が green でも branch protection や required review の有効化は証明しません。
Missing/contradictory な external evidence は Unknown のまま、担当者または provider が解決します。

[Standard adoption guide](standard-adoption-guide.ja.md) | [English](adopter-configuration.md) | [中文](adopter-configuration.zh-CN.md)

## ファイルサイズの任意設定
接続後、リポジトリ管理者はプライマリチェックアウトの `.ai/cockpit.toml` に次の設定を追加できます。省略すると検査は無効です。`red_bytes` と同値は黄色で、超えた場合のみ赤色になります。

```toml
[file_size]
red_action = "report_only"

[file_size.source]
yellow_bytes = 131072
red_bytes = 163840

[file_size.documentation]
yellow_bytes = 26215
red_bytes = 32768
```

対象リポジトリでは警告のみを表示し、検証や完了処理を止めません。既存の `red_action = "block"` は互換性のため読み込めますが、警告として扱います。`debt_baseline` で既存の負債と新規の超過を区別できます。Core には別途、必須の[ソースファイル予算](../reference/source-file-budget.ja.md)があります。
