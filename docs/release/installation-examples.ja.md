---
author: Ray
title: "公開パッケージのインストール"
description: "環境に合うパッケージを選び、マニフェストとアーカイブを照合して、実行ファイルの導入先を確認する。"
audience:
  - adopter
  - maintainer
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
keywords: [ai-cockpit, installation, release, homebrew, mcp]
---

# 公開パッケージのインストール

[配布とメンテナー手順](distribution.ja.md) · [English](installation-examples.md) · [简体中文](installation-examples.zh-CN.md)

## ソースバージョンに対応するインストール例

`<version>` は先頭の `v` を除いた対象バージョンに置き換えます。信頼する公開元の GitHub リポジトリで、該当 tag の公開済み Release を選びます。次の表から実機の OS と CPU に合うアーカイブを選び、tag だけで対応を判断しないでください。

スキーマ 2 のマニフェストには 5 ターゲット、スキーマ 3 のマニフェストには 1 ターゲットだけが含まれます。スキーマ 3 に Homebrew Formula は含まれません。対象が記載された Release だけを使ってください。旧スキーマ 1 には Intel macOS が含まれません。Linux は glibc 向けです。Linux musl と Windows ARM64 は対象外です。

| Target | `v<version>` アーカイブの例 |
| --- | --- |
| Apple Silicon macOS | `ai-cockpit-v<version>-aarch64-apple-darwin.tar.gz` |
| Intel macOS | `ai-cockpit-v<version>-x86_64-apple-darwin.tar.gz` |
| Linux ARM64（GNU） | `ai-cockpit-v<version>-aarch64-unknown-linux-gnu.tar.gz` |
| Linux x86_64（GNU） | `ai-cockpit-v<version>-x86_64-unknown-linux-gnu.tar.gz` |
| Windows x86_64 | `ai-cockpit-v<version>-x86_64-pc-windows-msvc.zip` |

### 展開前にマニフェストとアーカイブを照合する

1. 信頼する同じ Release から対象アーカイブ、`release-manifest.json`、`SHA256SUMS` を新しいローカルディレクトリにダウンロードします。Release tag がレビュー済みのコミットを指すことを確認します。別の Release、プレビューの成果物、ローカルのソースビルドは混ぜないでください。
2. `SHA256SUMS` に `release-manifest.json` とアーカイブの正確なファイル名の行がそれぞれ 1 件だけあることを確認します。SHA-256 は小文字の 16 進数 64 桁です。下の OS 別コマンドで手元の 2 ファイルの SHA-256 を計算し、各行と一致することを確認します。
3. 検証したマニフェストをテキストエディタで開き、`schemaVersion`、`version`、`tag` と、`commit` が Release tag のコミットと一致することを確認します。`artifacts` の対象と表の正確な `archive.filename` の組は 1 件だけでなければなりません。`archive.bytes` をダウンロードしたファイルの正確なバイト数と比較し、`archive.sha256` がチェックサム一覧と手元で計算した値の両方に一致することを確認します。欠落、重複、読み取り不能、不一致があれば展開やインストールはしません。
4. 出所も検証する場合は、公開元のアテステーション方針に従い、同じリポジトリとアーカイブを対象にしてください。チェックサムの照合は完全性の確認であり、出所を独立に証明するものではありません。

### macOS のインストール（Apple Silicon、Intel）

ダウンロード先で、引用符内のプレースホルダーを対象アーカイブの正確なファイル名に置き換えて実行します。

```text
shasum -a 256 release-manifest.json '<exact-archive-filename>'
```

照合後、確認したアーカイブを新しいディレクトリに展開し、通常の実行ファイル `ai-cockpit` を `$HOME/.local/bin` に置きます。そのディレクトリが PATH に含まれていることを確認し、`ai-cockpit --version` が選択したバージョンを表示することを確認します。

### Linux GNU install（ARM64、x86_64）

実機の CPU に合う GNU 版を使います。ダウンロード先で実行します。

```text
sha256sum release-manifest.json '<exact-archive-filename>'
```

照合後、確認したアーカイブを新しいディレクトリに展開し、通常の実行ファイル `ai-cockpit` を `$HOME/.local/bin` に置きます。そのディレクトリが PATH に含まれていることを確認し、`ai-cockpit --version` が選択したバージョンを表示することを確認します。

### Windows x86_64 install

x86_64 の ZIP を使います。ダウンロード先から、次の Windows PowerShell コマンド 1 行でハッシュを表示します。

```text
Get-FileHash -Algorithm SHA256 -LiteralPath 'release-manifest.json','<exact-archive-filename>'
```

照合後、確認した ZIP をエクスプローラーで新しいディレクトリに展開し、通常の実行ファイル `ai-cockpit.exe` をユーザーの bin ディレクトリ（例: `%USERPROFILE%\bin`）に置きます。必要に応じて Windows の設定からユーザー PATH に追加し、新しいターミナルを開きます。`ai-cockpit --version` が選択したバージョンを表示することを確認します。

install 後は[Getting started](../getting-started/README.ja.md)を参照してください。install は repository を attach せず、work を approval しません。AI Cockpit は scope、verification evidence、human decision を記録します。code review、provider permission、production isolation、組織の security control は別途必要です。
