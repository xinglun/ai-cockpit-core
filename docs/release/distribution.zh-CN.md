---
author: Ray
title: "发布与分发"
description: "如何按操作系统和处理器选择、校验并安装已公开的包。"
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

# 发布与分发

通过[安装指南](../getting-started/installation.zh-CN.md)查看如何选择和核对适合本机的公开包。没有对应的公开包，就停在这里，等发布方提供。

## 对应源码版本的安装示例

本节见 [对应源码版本的安装示例](installation-examples.zh-CN.md#对应源码版本的安装示例).

### Linux GNU 安装（ARM64 与 x86_64）

本节见 [Linux GNU 安装（ARM64 与 x86_64）](installation-examples.zh-CN.md#linux-gnu-安装arm64-与-x86_64).

### Windows x86_64 安装

本节见 [Windows x86_64 安装](installation-examples.zh-CN.md#windows-x86_64-安装).

### macOS 主安装方式

参见[macOS 安装](installation-examples.zh-CN.md#macos-安装apple-silicon-与-intel)。

### 验证 Release 制品

只有在该平台实装公开包通过后，才会向用户提供安装命令。已有标签或上传记录不能证明安装成功。

### 回滚

回滚时下载指定的历史 Release archive，验证其 manifest 与 digest 后再手动替换 binary。无版本号的
Homebrew Formula 始终跟踪当前 release，不是回滚选择器。

### MCP 与 repository attach

从已安装 runtime 启动本地 MCP adapter，并显式绑定 repository：

```bash
ai-cockpit mcp --repo /path/to/attached-repository
```

安装和 repository attach 是两个独立操作。审阅目标 Work Item 后再显式执行：

```bash
ai-cockpit attach --repo /path/to/repository
```

需要面向人的 MCP 结果时，使用明确 `workItemId` 和可选 `language` 调用 `work_item_outcome`。其文本 content
与 CLI 使用相同的 human handoff；`work_item_get` 仍是原始机器查询。

MCP client 配置示例（不同 client 的配置键可能不同）：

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

关键契约是 installed binary、`mcp` 子命令和显式 repository path。安装本身不会 attach 或修改 repository。

<details>
<summary>已迁移的发布资料</summary>

<a name="维护者流程"></a>
<a name="发布候选版本"></a>
<a name="干净源码发布"></a>
<a name="后续-candidate-的制品绑定-sbom-策略"></a>
<a name="n-1-schema-迁移验收"></a>

[维护者操作已移到单独的手册。](maintainer-publication.zh-CN.md#干净源码发布)

</details>
