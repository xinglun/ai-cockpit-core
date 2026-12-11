---
author: Ray
title: "AI Cockpit をインストールする"
description: "Repository を暗黙に attach せず、共有 Runtime を install・verify する。"
audience:
  - adopter
status: current
authority: canonical
verificationGate: docs_acceptance
capabilityClaims:
  - release_distribution
---

# AI Cockpit をインストールする

AI Cockpit は各プロジェクトにコピーせず、共用する実行プログラムとして導入します。

[macOS](../release/installation-examples.ja.md#macos-のインストールapple-siliconintel)・[Linux](../release/installation-examples.ja.md#linux-gnu-installarm64x86_64)・[Windows](../release/installation-examples.ja.md#windows-x86_64-install)の提供状況を確認します。対応するインストール手段が未確認なら、リポジトリの設定には進まず待ってください。

Install 済み executable は別に確認します。

```bash
ai-cockpit --version
```

Install だけでは `.ai/` の作成、project quality command の選択、Agent adapter の導入、
hosted CI の証明、production readiness の判断は行いません。これらは独立した reviewable
な repository 操作です。

インストール後に、使うリポジトリを別途設定します。`inspect`、`attach`、`doctor` で確認して接続します。インストールで作業が承認されるわけではありません。

Install 後は read-only-first route を使います。

```bash
repo=/path/to/repository
ai-cockpit inspect --repo "$repo"
ai-cockpit attach --repo "$repo"
ai-cockpit status --repo "$repo"
ai-cockpit doctor --repo "$repo"
```

報告された facts を review し、[最初の calibration](first-calibration.ja.md)と
[Adopter configuration](adopter-configuration.ja.md)へ進みます。private mirror や
local source checkout は public Release evidence ではありません。
[厳格な installation security](installation-security.ja.md)も確認してください。

[Getting started](README.ja.md) | [English](installation.md) | [中文](installation.zh-CN.md)
