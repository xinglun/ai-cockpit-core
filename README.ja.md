---
author: AI Cockpit maintainers
title: "AI Cockpit"
description: "AI coding agent のための repository governance：明示的な scope、verification evidence、監査可能な human decision。Rust 製で CLI と Model Context Protocol（MCP）interface を提供します。"
audience:
  - adopter
  - contributor
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
capabilityClaims:
  - repository_governance_layer
---

# AI Cockpit

[English](README.md) | [中文](README.zh-CN.md)

AI coding agent のための repository governance です。scope を明示し、verification evidence をレビュー可能にし、human decision を別に記録します。Rust 製の CLI と、Model Context Protocol（MCP）用の local adapter を提供します。

現在の唯一の North Star は HCI（人間とコンピュータのインタラクション）です。使う人がシステムを理解し、制御し、説明を受け、問題から回復できるようにします。エラーがゼロになるという約束ではありません。校正された人間と agent の信頼は、証拠と明示的な判断に支えられた、これらの対話の結果です。

## Agent が「完了」と言ったとき

変更は宣言した scope 内ですか。必要な check は現在の repository で実行されましたか。approval はレビュー中の変更に対して有効ですか。

作業開始前に、人が [Work Item Contract](docs/getting-started/first-work-item.ja.md) を記録します。タスク、agent が変更できる範囲、完了の確認方法、結果を approval できる人を明記します。verification はそこで定めた check と repository state の evidence を記録します。人の決定は明示され、監査できます。check に合格しても作業の approval にはなりません。

各 repository は専用の `.ai/` directory に governance state を保存します。

通常の repository-only 変更は `start --prepare` から始めます。Contract を記録します。preflight は作業と repository が開始可能かを確認します。人の判断が不要なら、編集前の repository snapshot（checkpoint）も保存します。

実装後、`verify` が Contract で指定された check の evidence を記録します。`finish` は evidence が現在の repository snapshot と一致するかを確認し、Work Item Outcome を記録します。`archive` は Work Item の記録を保存します。

検証と監査の証拠を保ち、実行中の Work Item で Runtime が示す次の操作に従います。通常のチーム変更は archive と人による完了判断を先に commit し、チーム既存のレビュー付き PR または MR の merge を確認してから作業ブランチと worktree を片付けます。Contract が外部リソースを明示的に紐づけている場合は、宣言された provider の証拠と片付けの要件を満たした上で close します。証拠の唯一のコピーがある worktree は保持してください。詳細は[Work Item のライフサイクル完了](docs/reference/work-item-lifecycle-closure.ja.md)を参照してください。

## ソースから build / install

この clean source snapshot は private repository 向けに準備されており、関連する GitHub Release やダウンロード可能な installer asset はまだありません。Cargo の version は source metadata であり、provider release の事実を示すものではありません。Rust を用意した checkout で次を実行します。

~~~bash
cargo install --path crates/cockpit-cli --locked --root "$HOME/.local" --bin ai-cockpit
export PATH="$HOME/.local/bin:$PATH"
ai-cockpit --version
~~~

Windows PowerShell では cargo install --path crates/cockpit-cli --locked --bin ai-cockpit を実行します。Cargo は user Cargo bin directory に executable を install します。repository は private のため、clone にはアクセス権のある GitHub account が必要です。

## 初回利用

操作権限のある repository を選び、attach 前に確認します。

~~~bash
repo=/path/to/repository
ai-cockpit inspect --repo "$repo"
ai-cockpit attach --repo "$repo"
ai-cockpit status --repo "$repo"
ai-cockpit doctor --repo "$repo"
~~~

Windows PowerShell では repository path を指定し、同じ初回利用手順を実行します。

~~~powershell
$repo = "C:\path\to\repository"
ai-cockpit inspect --repo $repo
ai-cockpit attach --repo $repo
ai-cockpit status --repo $repo
ai-cockpit doctor --repo $repo
~~~

inspect は repository facts を読み取ります。attach は governance state を保存する repository-local .ai/ directory を初期化します。Agent instructions の install や global MCP settings の変更は行いません。status は repository state と Runtime 互換性を要約します。doctor は attach 状態、protocol version、Runtime 互換性を確認します。実際の出力を確認してください。install や attach だけでは work の approval や verification を意味しません。最初の Work Item walkthrough は docs/getting-started/first-work-item.ja.md にあります。

release tooling は source に含まれていますが、asset と checksum は、この repository で実際の release が作成・検証された後にのみ案内してください。

## 境界

AI Cockpit は scope、宣言済み verification、evidence freshness、human decision を記録します。production sandbox は提供せず、branch protection も設定しません。外部 provider の identity も証明しません。人間による review や security policy を置き換えるものではありません。check の記録は、その check と repository state の evidence です。普遍的な安全性や性能向上を証明するものではありません。

## 続けて読む

- [Getting started](docs/getting-started/README.ja.md)
- [Capabilities and boundaries](docs/capabilities.ja.md)
- [Release と配布](docs/release/distribution.ja.md)
- [Agent workflow reference](docs/reference/agent-workflow.ja.md)
- [Contributing](CONTRIBUTING.md)
