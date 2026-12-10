---
author: AI Cockpit maintainers
title: "安装已发布的 AI Cockpit 软件包"
description: "安装已发布的 AI Cockpit 软件包"
audience:
  - adopter
  - maintainer
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
keywords: [ai-cockpit, installation, release, homebrew, mcp]
---

# 安装已发布的 AI Cockpit 软件包

[分发与维护者流程](distribution.zh-CN.md) · [English](installation-examples.md) · [日本語](installation-examples.ja.md)

## 对应源码版本的安装示例

将 `<version>` 换成所选版本号，不含开头的 `v`。先到可信发布方的 GitHub 仓库，选择该 tag 已公开的 Release。按下表匹配本机的操作系统和 CPU，不要仅凭 tag 判断支持情况。

Schema 2 清单含五个目标；schema 3 清单只含一个目标，不含 Homebrew Formula。仅使用确实列出本机目标的 Release。历史 schema 1 不包含 Intel macOS。Linux 归档面向 glibc，不支持 musl；Windows ARM64 也不在目标列表。

| Target | `v<version>` 归档示例 |
| --- | --- |
| Apple Silicon macOS | `ai-cockpit-v<version>-aarch64-apple-darwin.tar.gz` |
| Intel macOS | `ai-cockpit-v<version>-x86_64-apple-darwin.tar.gz` |
| Linux ARM64（GNU） | `ai-cockpit-v<version>-aarch64-unknown-linux-gnu.tar.gz` |
| Linux x86_64（GNU） | `ai-cockpit-v<version>-x86_64-unknown-linux-gnu.tar.gz` |
| Windows x86_64 | `ai-cockpit-v<version>-x86_64-pc-windows-msvc.zip` |

### 解压前核对下载的清单和归档

1. 从同一个可信 Release 下载目标归档、`release-manifest.json` 和 `SHA256SUMS` 到新的本地目录。确认 Release tag 指向已审查的提交。不要混用其他 Release、预演制品或本地源码构建。
2. 在 `SHA256SUMS` 中确认 `release-manifest.json` 和归档的完整文件名各有且仅有一条记录。每个 SHA-256 必须是 64 位小写十六进制。用下面对应平台的命令计算本地两个文件的摘要，分别与记录核对。
3. 用文本编辑器打开核验过的清单，检查 `schemaVersion`、`version`、`tag`，并确认 `commit` 与 Release tag 指向的提交一致。在 `artifacts` 中找到唯一匹配目标和表中完整 `archive.filename` 的记录；核对 `archive.bytes` 与下载文件的实际字节数，并确认 `archive.sha256` 同时匹配校验清单与本地计算结果。遇到缺失、重复、无法读取或任何不一致，停止，不解压、不安装。
4. 如果还要验证来源，按发布方的证明策略核对同一个仓库和归档。摘要校验能确认文件完整性，不能独立证明来源。

### macOS 安装（Apple Silicon 与 Intel）

在下载目录中，把引号内的占位符替换为准确的归档文件名：

```text
shasum -a 256 release-manifest.json '<exact-archive-filename>'
```

完成上述校验后，将归档解压到新目录，把普通可执行文件 `ai-cockpit` 放到 `$HOME/.local/bin`。确认该目录在 PATH 中，并检查 `ai-cockpit --version` 显示的是所选版本。

### Linux GNU 安装（ARM64 与 x86_64）

使用符合本机 CPU 的 GNU 归档。在下载目录中执行：

```text
sha256sum release-manifest.json '<exact-archive-filename>'
```

完成上述校验后，将归档解压到新目录，把普通可执行文件 `ai-cockpit` 放到 `$HOME/.local/bin`。确认该目录在 PATH 中，并检查 `ai-cockpit --version` 显示的是所选版本。

### Windows x86_64 安装

使用 x86_64 ZIP。在下载目录用这条 Windows PowerShell 命令显示摘要：

```text
Get-FileHash -Algorithm SHA256 -LiteralPath 'release-manifest.json','<exact-archive-filename>'
```

完成上述校验后，用文件资源管理器将 ZIP 解压到新目录，把普通可执行文件 `ai-cockpit.exe` 放到用户 bin 目录（例如 `%USERPROFILE%\bin`）。如有需要，在 Windows 设置中把该目录加入用户 PATH，再打开一个新终端。检查 `ai-cockpit --version` 显示的是所选版本。

安装后请参阅[开始使用](../getting-started/README.zh-CN.md)。安装不会 attach repository 或批准工作。AI Cockpit 记录范围、验证证据和人类决定，不替代代码审查、provider 权限、生产隔离或组织安全控制。
