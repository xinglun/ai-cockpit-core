---
author: Ray
title: "Getting started"
description: "共有 Runtime を install し、最初の repository を安全に attach する route。"
audience:
  - adopter
status: current
authority: canonical
verificationGate: docs_acceptance
capabilityClaims:
  - adopter_onboarding
---

# Getting started

設定が済んでいれば、「README のこの誤字だけ直して、ほかは変えないで」のように、いつもどおりエージェントに指示します。AI Cockpit の案内に沿って作業するエージェントが、現在の作業、次の手順、あなたの判断が必要な場面を伝えます。手順ごとのコマンドを自分で実行する必要はありません。

## 初回設定

1. [インストール手順](installation.ja.md)で、ご利用の OS・CPU 向けの公開パッケージを照合してインストールします。対応パッケージがなければ、ここで止めます。
2. `ai-cockpit inspect --repo /path/to/repository`、続けて `ai-cockpit attach --repo /path/to/repository` を実行します。
3. `ai-cockpit status --repo /path/to/repository` と `ai-cockpit doctor --repo /path/to/repository` を実行します。
4. 必要な場合だけ Agent adapter を install します。`attach` は Agent file や global MCP configuration を変更しません。
5. [最初の確認](first-calibration.ja.md)に従い、プロジェクトの責任者がそのプロジェクトのチェックを一つ確認します。
6. そのリポジトリで[最初の小さな Work Item](first-work-item.ja.md)を試します。準備済みなら同じ項目を続け、なければそのまま開始します。

外部レビューやホスト型 CI、組織での利用を始める前に[導入時の設定](adopter-configuration.ja.md)を確認します。手元で小さく試すための手順とは別です。

Install は共有 Runtime の操作で、repository attach は明示的な操作です。attach は repository-local
`.ai/` を作成します。1 つの Runtime は複数 repository を扱えますが、Work Item、evidence、active context は共有しません。

## 最初の 4 段階を分ける

最初の route には 4 つの異なる decision があります。前の段階が成功しても、次の段階の
approval にはなりません。

1. **インストール:** 対応する公開パッケージを選び、照合してから[インストール](installation.ja.md)します。
2. **Repository attach:** target を inspect して repository-local `.ai/` state を作ります。attach は work を
   approve せず、global Agent settings も install しません。
3. **Calibration:** read-only profile candidate を review し、project-owned quality command を確認します。
   [Repository profile calibration](calibration.ja.md)を参照してください。
4. **最初の governance Work Item:** scope と authority を宣言し、preflight と checkpoint を通し、evidence を集め、
   visible Outcome を届け、人の decision を得ます。[最初の Work Item](first-work-item.ja.md)を参照してください。

[Work Item のライフサイクル完了](../reference/work-item-lifecycle-closure.ja.md)から、
通常の手順または明示的に紐づく外部リソースの手順を選びます。どちらも検証の証拠と人の判断を個別に記録します。

## Reader routes

- [30 秒で開始](30-second-start.ja.md) — inspect、attach、status、doctor。
- [Installation](installation.ja.md) — immutable public Runtime と repository の分離。
- [Repository profile calibration](calibration.ja.md) — project-owned quality command 1 件の確認。
- [Standard adoption guide](standard-adoption-guide.ja.md) — 完全な adoption sequence。
- [Security と Release verification](security-release-verification.ja.md) — supply-chain/external evidence boundary。
- Examples: [Android](examples/android.ja.md)、[iOS](examples/ios.ja.md)、[Java](examples/java.ja.md)。

最初の Work Item 後は [Features](../features/README.ja.md) と
[Operations](../operations/README.ja.md) に進みます。

[Documentation home](../README.ja.md) | [English](README.md) | [中文](README.zh-CN.md)
