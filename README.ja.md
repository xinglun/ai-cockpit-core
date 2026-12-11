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

## 使う前に何を覚える？

新しい手順を先に覚える必要はありません。慣れている小さな作業で、変更してよい範囲を伝え、作業後に結果を確認します。用語は必要な場面で紹介します。手元で試すだけなら、サーバーやチームの CI は不要です。

[初回ガイド](docs/getting-started/README.ja.md) | [結果を見て自分の判断が必要か確認](docs/reference/how-to-read-cockpit-status.ja.md)

[できることと限界](docs/capabilities.ja.md) | [ドキュメント](docs/README.ja.md) | [コントリビューション](CONTRIBUTING.md)
