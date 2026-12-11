---
author: Ray
title: "AI Cockpit"
description: "AI coding agent のための repository governance：明示的な scope、verification evidence、監査可能な human decision。Rust 製で CLI と Model Context Protocol（MCP）interface を提供します。"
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


AI Cockpit は、AI コーディングエージェントが行った作業を確認するためのツールです。どこまで変更してよかったか、実際にどの検証が走ったか、まだ人の判断が必要かを別々に記録します。エージェントの「完了しました」だけで判断する必要はありません。

**始めるには何が必要ですか？** ローカルで使うだけならサーバーもチームの CI 設定も不要です。対象プラットフォームの公開パッケージがあれば使い、ソースだけなら Rust でビルドします。まず変更を加えずにリポジトリを確認し、接続するか決められます。

**初めての方は** [操作権限のあるリポジトリで試す](docs/getting-started/README.ja.md)ところから。チームの CI 設定やエージェント用アダプターの導入は先に必要ありません。[すでに結果が表示されているなら、人が引き取るべきか確認する](docs/reference/how-to-read-cockpit-status.ja.md)ところへ進んでください。

## Agent が「完了」と言ったとき

たとえば「コードには触れず、文書を一ページだけ直して」と頼みます。変更してよいファイルと必要な確認を、作業前に決めます。この取り決めが **Work Item Contract（作業の合意）** です。作業後は、実際の変更と検証結果を取り決めと照らし合わせます。証拠がない、または現在の変更に対応していない場合は、何が未確認で次に何をすべきかを結果で確認します。検証の合格は、人による承認の代わりにはなりません。

コマンドラインから直接利用でき、ローカルの MCP アダプターからも接続できます。記録はリポジトリごとの `.ai/` に保存され、作業状態をほかのリポジトリと共有しません。

## ソースから build / install

Cargo のバージョンはチェックアウトしたソースの情報です。リポジトリの公開範囲や、リリース・インストーラーの有無を示すものではありません。Rust を用意したチェックアウトで次を実行します。

~~~bash
cargo install --path crates/cockpit-cli --locked --root "$HOME/.local" --bin ai-cockpit
export PATH="$HOME/.local/bin:$PATH"
ai-cockpit --version
~~~

Windows PowerShell では cargo install --path crates/cockpit-cli --locked --bin ai-cockpit を実行します。Cargo は user Cargo bin directory に executable を install します。

## 初回利用

[初回利用ガイド](docs/getting-started/README.ja.md)に沿って、対象を確認してから明示的に接続し、小さな変更で試します。操作権限のあるリポジトリを選んでください。接続はローカルの `.ai/` を作成しますが、変更を承認したりエージェントのグローバル設定を変えたりしません。

具体的なコマンドと証拠の順序は[最初の Work Item](docs/getting-started/first-work-item.ja.md)にあります。`start --prepare` による開始前確認（preflight）と編集前の記録（checkpoint）、`verify`、`finish`、`archive`、該当する人の `close` の順です。途中の結果を無視して、後続のコマンドだけを実行しないでください。

## 境界

AI Cockpit は scope、宣言済み verification、evidence freshness、human decision を記録します。production sandbox は提供せず、branch protection も設定しません。外部 provider の identity も証明しません。人間による review や security policy を置き換えるものではありません。check の記録は、その check と repository state の evidence です。普遍的な安全性や性能向上を証明するものではありません。

## 続けて読む

- [文書の入口](docs/README.ja.md)：目的に合う案内を選ぶ。
- [できることとできないこと](docs/capabilities.ja.md)：確認できる範囲を知る。
- [インストールと検証](docs/getting-started/installation.ja.md)：公開パッケージを選ぶか、公開前にソースから導入する方法を確認する。
- [エージェントの作業手順](docs/reference/agent-workflow.ja.md)：コマンドと証拠の詳細を参照する。
- [コントリビューションガイド](CONTRIBUTING.md)：AI Cockpit プロジェクト自体に参加する。
