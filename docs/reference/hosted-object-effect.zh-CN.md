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

Agent 可以参考宿主提供的显示名称，把用户的话翻译成类型明确的操作建议。显示名称只帮助 Agent 找到工具。适配器提供实际操作、对象和目的地，不决定能不能做。AI Cockpit 审核的是：这个 Agent 能不能在当前工作项里，用这个工具做这一次操作。不是给工具本身授权。

受管调用将配置好的远端分支上一次成功同步的规则作为输入之一，而不是当前授权的证明。AI Cockpit 以同步下来的 Git 版本为基准，比对本地规则文件与同步版本内容的 SHA-256；只在本地修改、暂存或提交，都不会让规则生效。执行时不会每次去查远端。宿主必须提供独立的当前登记状态和权限证据，并由提供方在操作生效点强制执行精确的当前判定。

使用已同步规则生成 Scope 时，直接开始新建的受保护 WI。如果已有的受保护草稿缺少可核对的恢复证据，激活会在改写 Contract 或 Summary 之前被拒绝。普通草稿的激活不变。

1. 宿主选择目标仓库并认证任务会话，从可信来源精确绑定当前调用者、工作项、批准范围、效果、操作、对象和必要的目的地。对同一个已批准的调用，重连后仍使用同一尝试标识。
2. 宿主用一个固定提供方、权限读取器和持久记录组成 `RegisteredObjectEffect`。操作生效时，提供方必须执行 AI Cockpit 对这一次具体操作的判定，并独立核对其回执。随后将 `HostedObjectTool` 传给 `serve_with_hosted_object_tool`。[可编译的 MCP 测试](../../crates/cockpit-mcp/tests/hosted_object_tool.rs) 展示了接法，使用无害的本地操作和测试记录，不是生产提供方。 只有当前服务的工作树、观察到的仓库标识和 Runtime 仍与宿主绑定一致时，才会列出或执行该工具。

   公开工具前，用已接入的精确工作树与仓库调用 `ConfiguredObjectPolicySession::synchronize`，并通过 `.with_synced_policy(&session)` 绑定执行器。如果同步版本中存在项目规则，用 `.with_policy_selector(binding, selector)` 登记精确的操作绑定和选择器；不要从请求参数推导。每次受保护操作之前，宿主的 `ObjectEffectAuthority::project_rule_enrollment` 必须返回独立的 `ObjectRuleEnrollment`，精确绑定仓库、配置的端点和引用以及当前权限版本。`NeverEnrolled` 要求同步版本和当前规则摘要都不存在；`Current` 要求两者都与证实的精确摘要一致。缺少观察、`Unknown`、`PreviouslyEnrolledMissing` 或绑定不一致时，在记录尝试之前拒绝操作。默认方法不返回观察。不得从对象仓库、本地缓存或请求参数自行生成这种证据。远端规则文件不存在，不代表项目从未登记。当会话观察到以前同步的规则消失时，`session.refresh()` 拒绝降级，并使该规则策略不可用，直至重新证实当前规则。宿主需要在会话重新构建后仍保有独立登记证据。规则提交是独立操作。这些接口约束不等于实现了生产提供方，也不证明提供方的权限保管与原子生效检查。
3. 只有该宿主连接才会列出 `invoke_hosted_object_effect`。它不接受业务参数，不能选对象或目的地、生成批准，也不会返回可在别处执行的许可。已记录的结果包含独立观察到的证据摘要。结果未确认不等于成功，不要重新执行或换一个尝试标识绕行。规则策略无法核实或版本变化时，保留原有拒绝代码，并补充安全的恢复方向（`policy_unverified` 或 `rule_version_changed`）；不会提供通过确认来绕过保护的选项。

这里管的是 Agent 通过已注册路径执行的动作，不是人的手工操作。例如，Agent 能不能通过已接入的工具发邮件，由 AI Cockpit 判断；人自己在邮箱里发邮件，不归 AI Cockpit 管。未接入的 Agent 路径也不在保护范围内。无法执行判定或独立核对结果的操作，不能当作受保护能力开放。
