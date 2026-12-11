---
author: Ray
title: "跨 Work Item 协调"
description: "连接工作项依赖时，确认协调存储和与目标绑定的证据如何使用。"
audience: [adopter, maintainer]
status: current
authority: canonical
verificationGate: docs_acceptance
---

# 跨 Work Item 协调

Runtime 负责生命周期和协作接口，并读写协作存储。

## 支持边界

协调根目录由 Git 的 common directory 解析，因此同一仓库的 linked worktree
可以协作。独立 clone 和跨机器协调不支持。记录位于
`.ai-cockpit/coordination/v1/`，并绑定仓库、WI、Contract、worktree/head、候选
Runtime 能力和执行代次。组合入口还会验证执行仓库与协调存储属于同一 Git common
directory；独立 clone 即使复制了相同 repository id 也不满足此条件。

登记与查询都会从 canonical Git topology 和 active Contract 重新观察这些绑定；
调用方声明的 repository id、branch、head、Contract digest 或 evidence 路径本身
不构成准入事实。后续登记观察到 head、Contract 或 declaration 改变时会追加去重的
Impact 事件。Outcome 发布只提供信息，不会使消费者失效；恢复记录会保存当前提供方
代次、head 和 Contract digest，因此提供方已经进入新代次后仍可解决旧事件，不需要
删除历史。

普通单 WI 生命周期仍是快速路径：除非 WI 明确参与协作，否则不扫描、不写入
协调存储。

只读查询：

```text
ai-cockpit work-item coordination inspect --repo <path>
```

登记、影响报告、暂停请求/确认、恢复消费和组合验证都是显式写入入口：

```text
ai-cockpit work-item coordination register --repo <path> --input registration.json
ai-cockpit work-item coordination report-impact --repo <path> --input event.json
ai-cockpit work-item coordination publish-outcome --repo <path> --id <wi> --generation <n> --outcome-id <outcome>
ai-cockpit work-item coordination request-pause --repo <path> --input request.json
ai-cockpit work-item coordination acknowledge --repo <path> --request-id <id> --state acknowledged
ai-cockpit work-item coordination resume --repo <path> --id <wi> --generation <n>
ai-cockpit work-item coordination recover --repo <path> --event-id <id> --consumer-work-item-id <wi> --consumer-generation <n>
ai-cockpit work-item composition --repo <path> --id <wi> --generation <n> --input composition.json
```

查询不会修复、消费、确认或创建目录。恢复消费按事件、提供方代次和消费者
代次幂等；旧代次会被拒绝。影响事件按身份去重，只阻塞受影响消费者，无关 WI
继续执行。暂停请求、确认、安全暂停、不可用/过期和恢复是不同状态。
每次状态迁移先校验调用方提供的 request ID，再读取请求记录；读取后先将记录中的 target WI ID
校验为安全路径组件，再解析 registration 路径。加载 registration 后，必须先确认其内嵌
workItemId 与安全 target 完全一致，然后才核验 registration facts 或解析 Contract 路径。
被篡改或身份不匹配的记录会被拒绝，请求字节保持不变。

请求级观察只保证当前请求内的一致性，不会跨进程传递协作事件。新进程只能看到显式
写入已经持久化的事件。

发布成果是针对当前登记代次和已声明成果的显式写入。Runtime 会核验当前消费者
要求的验证 receipt，再追加绑定精确证据字节的 `OutcomePublished` 事件。只读查询
不会发布、修复或消费事件；发布后若证据字节改变，该绑定失效，不能满足验证依赖。

### 旧资源预约隔离

**只有依赖这项资源的工作项需要等，无关工作可照常继续。** 如果受影响的工作必须继续推进，由有权的人员决定保留隔离，还是把这一个资源 ID 从今后的分配中停用。不要仅凭报告复用或删除资源；独立运行的 CLI 和 MCP 只报状态。

CLI 和 MCP 检查会把旧世代或无法与当前登记对应的预约显示为已隔离。资源 ID 不当作文件路径解释，
也不能据此证明占用者已停止。报告标明具体预约，分别显示占用时和当前的世代。不复用原 ID，
保留原占用和证据；无关工作项仍可继续。

无法确认安全复用时，由人选择继续隔离，或将一个明确选定的逻辑资源 ID 从今后的分配中退役。
逻辑退役不等于释放物理占用、删除资源或证据，也不授权使用替代资源。使用另一资源须有独立授权，
并验证两者确实隔离。清理回查（Backfill）等其他受管操作成功，或来自其他资源、平台、提供方的证据，
都不能证明这里可以安全复用。

独立运行的 CLI 和 MCP 只报告。没有可信确认提供方时，无法验证真人决定或登记退役。
读取报告不会发起或授予批准，也不会改动预约。

嵌入 Core 的宿主可以用 `plan_logical_resource_retirement`，从仍被占用且当前登记已换代的预约中，
精确选定一个不透明 ID。宿主在 Core 之外取得真人明确批准，再把签名决定和可信验证器交给
`apply_logical_resource_retirement`。Core 在锁内重新核对对象，只写不可变的逻辑退役回执。
物理停用仍未证实，原占用继续保留。用仍有效的同一份证明重试，只返回原回执，不追加或覆盖。
这个接口不代表独立运行的 CLI 或 MCP 已接入确认宿主。

### MCP 身份字段

`work_item_coordination` schema 按 action 限定字段。`publish-outcome` 使用
`providerWorkItemId`、`providerGeneration` 和 `outcomeId`；旧的
`workItemId`/`generation` 组合仅作为此 action 的兼容别名。`resume` 中这两个字段
指被恢复的 Work Item。`recover` 使用 `eventId`、`consumerWorkItemId` 和
`consumerGeneration`；不可变 event 本身标识 provider。多余或混用的身份字段会被拒绝。

```json
{"action":"publish-outcome","providerWorkItemId":"WI-PROVIDER","providerGeneration":3,"outcomeId":"api"}
{"action":"recover","eventId":"impact-1","consumerWorkItemId":"WI-CONSUMER","consumerGeneration":2}
```

组合验证会先刷新依赖准入，并在启动任何验证进程前拒绝安全暂停的目标。Runtime
随后核验目标 topology、每个已登记参与者的 head/Contract、完整的必需检查覆盖和
前置条件，再在临时 linked worktree 中按声明顺序组合。准备完成后，每个动作边界都会
重新核验准入及参与者/目标身份；复用节点在共享协调锁内再次核验准入和身份，并持锁直到
复用记录追加且持久化；实际执行节点则持锁直到子进程创建。先提交的暂停或失效事件会阻止复用
或启动；任一动作被接受后到达的请求在下一个安全边界生效。active Contract 的必需
`verification` 检查可声明 `coversScenarios` 和 `coversConstraints`；这些字段由
Contract digest 与精确必需检查身份绑定。composition 输入中的标签只是描述性断言，不能
作为覆盖证据；未映射标签或缺少 Contract 映射会在启动进程前 fail closed。它复用共享的有界验证执行器，
必需 Contract 检查也会拒绝非空的 `CompositionCommand.environment` overlay：当前 typed
`VerificationCheck` 没有环境声明字段，因此调用方提供的值无法绑定到该检查。Runtime 观察有效环境
用于身份和复用，不代表授权 overlay 改写 Contract 要求的检查。
具有有限超时和有界输出；启动进程前先落盘 in-progress attempt，逐节点落盘，并记录
超时、父进程中断可恢复状态和清理结果。Runtime 会持久记录活动 node 和 verifier 进程组身份。
只有确认进程组已停止后重试才会清理临时 worktree。Unix 还会检查同一用户的进程 cwd 和
worktree 下的打开文件句柄，以拦截仍在引用该树的 detached session 后代；检查不完整时
fail closed。Windows 由 executor 的 kill-on-close process job 管理后代。只有终态 receipt
内部一致，Outcome 才展示通过或可复用检查。调用方提供的 identity digest 不授权复用：
Runtime 会观察目标 tree、锁文件和配置文件、实际解析的 executable、有效进程环境及
声明的输入文件。只有实际观察到的 executable、命令、有效环境、声明输入文件字节和
上游 receipt 与成功前序节点一致时才复用；缺少或无法观察的节点输入会禁用复用。
完全重复可以启动零进程；声明输入变化会重跑对应节点及其依赖节点。

CLI 与 MCP 调用同一仓库服务。Outcome 分开展示实现、临时组合、当前组合适用性、
真实目标合并和清理；目标或参与者事实变化后，历史通过仍保留但会标为过期。没有证明
的收益或缺少可比基线会保持为未知，不会被写成性能结论。
