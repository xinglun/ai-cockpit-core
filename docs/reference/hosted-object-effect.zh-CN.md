---
author: Ray
title: 在 MCP 中接入受保护的对象操作
description: 可信宿主如何接入仅能执行预绑定操作的 MCP 服务。
audience: [maintainer]
status: current
authority: translation
canonical: docs/reference/hosted-object-effect.md
verificationGate: docs_acceptance
---

# 在 MCP 中接入受保护的对象操作

这是可信宿主的嵌入 API，不是标准 `ai-cockpit mcp` 自带的工具。宿主可以在私有、已认证的任务连接中接入一个预先固定的操作。对象仓库可以声明项目规则和操作能力，但不能注册执行提供方、认证调用者或把规则声明当作执行授权。对象仓库无需用 Rust；由可信宿主链接 Rust 库。

Agent 可以参考宿主提供的显示名称，把用户的话翻译成类型明确的操作建议。显示名称只帮助发现工具，真实效果和绑定仍由可信宿主解析，建议本身不授予权限。

1. 宿主选择目标仓库并认证任务会话，从可信来源精确绑定当前调用者、工作项、批准范围、效果、操作、对象和必要的目的地。对同一个已批准的调用，重连后仍使用同一尝试标识。
2. 宿主用一个固定提供方、权限读取器和持久记录组成 `RegisteredObjectEffect`。提供方必须在正式生效时核对当前规则和权限，并独立观察该操作的确切回执。随后将 `HostedObjectTool` 传给 `serve_with_hosted_object_tool`。[可编译的 MCP 测试](../../crates/cockpit-mcp/tests/hosted_object_tool.rs) 展示了接法，使用无害的本地操作和测试记录，不是生产提供方。 只有当前服务的工作树、观察到的仓库标识和 Runtime 仍与宿主绑定一致时，才会列出或执行该工具。
3. 只有该宿主连接才会列出 `invoke_hosted_object_effect`。它不接受业务参数，不能选对象或目的地、生成批准，也不会返回可在别处执行的许可。已记录的结果包含独立观察到的证据摘要。结果未确认不等于成功，不要重新执行或换一个尝试标识绕行。

保护只覆盖宿主控制路径中已注册的操作，不会覆盖绕过该路径的调用，也不会为无法约束执行或独立核对结果的宿主补出能力。
