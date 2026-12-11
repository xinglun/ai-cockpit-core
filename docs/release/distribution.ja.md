---
author: Ray
title: "Release と配布"
description: "OS と CPU に対応する公開パッケージの選択・照合・インストールを案内します。"
audience:
  - adopter
status: current
authority: translation
canonical: docs/release/distribution.md
verificationGate: docs_acceptance
capabilityClaims:
  - release_distribution
keywords: [ai-cockpit, installation, release, homebrew, mcp]
---

# Release と配布

[インストール手順](../getting-started/installation.ja.md)で、対応する公開パッケージを確認します。対応パッケージがなければ、インストールせず公開を待ってください。

## ソースバージョンに対応するインストール例

移動先: [ソースバージョンに対応するインストール例](installation-examples.ja.md#ソースバージョンに対応するインストール例).

### Linux GNU install（ARM64、x86_64）

移動先: [Linux GNU install（ARM64、x86_64）](installation-examples.ja.md#linux-gnu-installarm64x86_64).

### Windows x86_64 install

移動先: [Windows x86_64 install](installation-examples.ja.md#windows-x86_64-install).

### macOS の primary install

[macOS のインストール手順](installation-examples.ja.md#macos-のインストールapple-siliconintel)を参照してください。

### Release artifact の verify

利用者向けの手順を掲載するには、対象環境で公開パッケージのインストール確認が必要です。アップロードやタグだけではインストールを確認したことになりません。

### Rollback

Rollback では、名前付きの過去 Release archive を取得し、manifest と digest を verify してから binary を
手動で置き換えます。Version を持たない Homebrew Formula は current release を追跡するため、
rollback selector ではありません。

### MCP と repository attach

Installed runtime から repository を明示して local MCP adapter を起動します。

```bash
ai-cockpit mcp --repo /path/to/attached-repository
```

Install と repository attach は別操作です。対象 Work Item を review してから明示的に実行します。

```bash
ai-cockpit attach --repo /path/to/repository
```

人間向けの MCP result が必要な場合は、明示的な `workItemId` と任意の `language` で `work_item_outcome` を
呼び出します。text content は CLI と同じ human handoff であり、`work_item_get` は raw machine lookup のままです。

MCP client configuration の例です（client ごとに configuration key は異なります）。

```json
{
  "mcpServers": {
    "ai-cockpit": {
      "command": "ai-cockpit",
      "args": ["mcp", "--repo", "/path/to/attached-repository"]
    }
  }
}
```

重要な contract は installed binary、`mcp` subcommand、明示的な repository path です。Install 自体は
attach や repository mutation を行いません。

<details>
<summary>移動したリリース資料</summary>

<a name="メンテナー向けの手順"></a>
<a name="candidate-の公開"></a>
<a name="クリーンな公開ソースのリリース"></a>
<a name="以降の-candidate-に対する-artifact-bound-sbom-policy"></a>
<a name="post-release-adopter-acceptance"></a>
<a name="n-1-スキーマ移行の受け入れ検証"></a>

[メンテナー向け手順は別のガイドに移動しました。](maintainer-publication.ja.md#クリーンな公開ソースのリリース)

</details>
