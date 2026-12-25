---
author: Ray
title: "Linux・Windows 公開パッケージの照合"
description: "公開パッケージをクリーンな対象環境で照合し、確認したコマンドを利用者向けの案内に反映します。"
audience:
  - maintainer
status: current
authority: canonical
verificationGate: docs_acceptance
---

# Linux・Windows 公開パッケージの照合

以下のファイル名やコマンドはメンテナーの照合用の例です。利用者向けの案内に転載しません。実際の公開パッケージをクリーンな環境に導入して承認済みバージョンを確認し、対象に結び付く記録を残した後、使えた一つのコマンドだけを掲載します。

Linux では検証済みのコマンドを一つ掲載します。Windows では端末コマンドではなく、公開済みの実際のインストーラーへのダウンロードリンクを一つ掲載します。クリーンな対象環境で同じインストーラーが承認済みの版を導入できることを確認し、記録を残してください。下の ZIP の照合だけではインストーラーの確認になりません。

#### ソースバージョンに対応するインストール例

`<version>` は先頭の `v` を除いた対象バージョンに置き換えます。信頼する公開元の GitHub リポジトリで、該当 tag の公開済み Release を選びます。次の表から実機の OS と CPU に合うアーカイブを選び、tag だけで対応を判断しないでください。

該当する公開リリースや対応パッケージが見つからない場合は、インストールしません。

以下のアーカイブ手順は Linux と Windows 用です。対象が記載された公開版だけを使います。Linux は glibc 向けで、Linux musl と Windows ARM64 は対象外です。

| Target | `v<version>` アーカイブの例 |
| --- | --- |
| Linux ARM64（GNU） | `ai-cockpit-v<version>-aarch64-unknown-linux-gnu.tar.gz` |
| Linux x86_64（GNU） | `ai-cockpit-v<version>-x86_64-unknown-linux-gnu.tar.gz` |
| Windows x86_64 | `ai-cockpit-v<version>-x86_64-pc-windows-msvc.zip` |

### 展開前にマニフェストとアーカイブを照合する

1. 信頼する同じ Release から対象アーカイブ、`release-manifest.json`、`SHA256SUMS` を新しいローカルディレクトリにダウンロードします。Release tag がレビュー済みのコミットを指すことを確認します。3 ファイルのどれかがなければ、別の場所のファイルで補わずに停止します。
2. `SHA256SUMS` に `release-manifest.json` とアーカイブの正確なファイル名の行がそれぞれ 1 件だけあることを確認します。SHA-256 は小文字の 16 進数 64 桁です。下の OS 別コマンドで手元の 2 ファイルの SHA-256 を計算し、各行と一致することを確認します。
3. 検証したマニフェストをテキストエディタで開き、`schemaVersion`、`version`、`tag` と、`commit` が Release tag のコミットと一致することを確認します。`artifacts` の対象と表の正確な `archive.filename` の組は 1 件だけでなければなりません。`archive.bytes` をダウンロードしたファイルの正確なバイト数と比較し、`archive.sha256` がチェックサム一覧と手元で計算した値の両方に一致することを確認します。欠落、重複、読み取り不能、不一致があれば展開やインストールはしません。
4. 出所も検証する場合は、公開元のアテステーション方針に従い、同じリポジトリとアーカイブを対象にしてください。チェックサムの照合は完全性の確認であり、出所を独立に証明するものではありません。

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
