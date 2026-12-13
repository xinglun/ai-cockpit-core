---
author: Ray
title: "AI Cockpit"
description: "AI coding agent のための repository governance：明示的な scope、verification evidence、監査可能な human decision。"
audience:
  - adopter
  - contributor
status: current
authority: canonical
verificationGate: docs_acceptance
capabilityClaims:
  - repository_governance_layer
---

# AI Cockpit

[English](README.md) | [中文](README.zh-CN.md)

AI エージェントにコードの変更を任せたあと、「完了しました」を信じるしかない。AI Cockpit を使うと、変更を許可した範囲、実際の変更、実行された確認、そして自分の判断が必要かどうかが分かります。

たとえば「README の一文だけ直して、コードには触れないで」と頼みます。完了報告が来たら、実際の変更と確認結果を約束に照らして見られます。必要な確認が行われていなければ、何が未確認かが分かります。

**開発中の保護機能：** エージェントに、ログイン画面を直してプロジェクトのリポジトリにプルリクエストを出すよう頼みます。誰かがエージェントにリポジトリ全体を外部へ送るよう直接指示したり、参照先のページに同じ指示が書かれていたりしたらどうなるでしょうか。ルールを強制できる経路では、送信だけを止め、理由と次にできることを伝えます。修正とプルリクエストはそのまま進められる設計です。[保護できることと限界](docs/capabilities.ja.md#注意が必要な操作の保護)。

## 使う前に何を覚える？

先に手順を覚える必要はありません。リポジトリとエージェントで AI Cockpit を使えるようにしたら、いつもどおりエージェントに指示するだけです。AI Cockpit が進め方を案内し、エージェントが今していること、次の作業、あなたの判断が必要な場面を伝えます。案内に沿って進めてください。

[初回ガイド](docs/getting-started/README.ja.md) | [結果を見て自分の判断が必要か確認](docs/reference/how-to-read-cockpit-status.ja.md)

[できることと限界](docs/capabilities.ja.md) | [ドキュメント](docs/README.ja.md) | [コントリビューション](CONTRIBUTING.md)
