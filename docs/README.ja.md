---
author: Ray
title: "AI Cockpit ドキュメント"
description: "AI Cockpit を理解・採用・運用するための reader-first documentation home。"
audience:
  - adopter
  - contributor
status: current
authority: canonical
verificationGate: docs_acceptance
capabilityClaims:
  - documentation_architecture
---

# AI Cockpit ドキュメント

[English](README.md) | [简体中文](README.zh-CN.md)

必要な作業から選んでください。最初から順に読む必要はありません。

## ここから開始

はじめて導入する場合は [導入ガイド](getting-started/README.ja.md) を使います。Runtime を導入済みなら [短い接続手順](getting-started/30-second-start.ja.md) へ進みます。

## Canonical reader routes

一覧は用途別です。 [できること](features/README.ja.md) · [運用](operations/README.ja.md) · [リファレンス](reference/README.ja.md)

リファレンスは調べるためのもので、先に読む必要はありません。

## Reader goal から選ぶ

| やりたいこと | 確認できること |
| --- | --- |
| [結果を読み、対応が必要か判断する](reference/how-to-read-cockpit-status.ja.md) | 止まった箇所、確認済みの事実、次に対応する人を確認します。 |
| [止まった手順を復旧する](reference/troubleshooting.ja.md) | 症状から安全な次の操作を探します。 |
| [Outcome を渡す](reference/outcome-report.ja.md) | 結果・証拠・不確かな点・次の操作を伝えます。 |
| [管理対象の作業を始める](getting-started/first-work-item.ja.md) | 機能の概要ではなく実際の手順を使います。 |
| [複数の Work Item を並行して進める](reference/parallel-work-items.ja.md) | 作業範囲、並行枠、引き継ぎの境界を確認します。 |
| [過去の実装知識を探す](reference/implementation-knowledge.ja.md) | 証拠と結び付いた記録を調べ、作業の認可とは区別します。 |
| [MCP クライアントをつなぐ](capabilities.ja.md#mcp-を使う) | 対象リポジトリを指定する起動方法と応答の意味を確認します。 |
| [設定項目を調べる](reference/configuration.ja.md) | 導入手順を読み直さず、項目と既定値を確認します。 |
| [公開版をインストールする](getting-started/installation.ja.md) | 利用する環境に合った手順を選びます。 |
| [公開配布物を照合する](getting-started/security-release-verification.ja.md) | 配布物を使う前に識別情報と完全性を確認します。 |

## Technical reference

- [設計思想](philosophy.ja.md)
- [アーキテクチャ](architecture.ja.md)
- [Repository Protocol v1](protocol/v1/specification.ja.md)
- [セキュリティと脅威モデル](security/threat-model.ja.md)
- [脆弱性を報告する](security/vulnerability-reporting.ja.md)
