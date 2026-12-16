---
author: Ray
title: "首个 Work Item"
description: "验证首项已获授权的改动，展示当前证据，并明确谁接手、下一步是什么。"
audience:
  - adopter
  - contributor
status: current
authority: canonical
verificationGate: docs_acceptance
capabilityClaims:
  - cli_lifecycle
---

# 完成第一个工作项

**目标：** 做一项范围小、已获授权的改动，运行这个项目事先约定的检查，并让负责人一眼看出检查了什么、下一步是谁做。在本地做这次练习，不用另建后端、接团队 CI、发布或批准结果。本地检查通过，只能证明这次检查的结果。

- **第一次练习：** 选已接入、且你有权修改的仓库，[由项目负责人确认确切的检查命令](first-calibration.zh-CN.md)。尚未获准时，只检查现状，或按下文保留待确认的草稿。
- **团队正式采用：** 另走[采用方配置](adopter-configuration.zh-CN.md)，处理评审策略、安全和 CI。不要把这些组织操作塞进第一次练习。
- **已有工作项 ID：** [继续原工作项](#continue-the-same-work-item)。暂停或执行失败不是另开一项的理由。

## 1. 先约定工作，再改文件

一个工作项就是一次改动和它的证据。写清为什么改、哪几个路径能改、哪些不动、怎样才算达标、负责人确认的检查命令。Runtime 会把这个约定存为 Contract，不需要手写文件。约定 Runtime 需要决策时由谁决定。团队仓库如绑定开发分支，应从实际跟踪的基线启用专用任务分支和工作树。没有远端时按[工作树和基线规则](../reference/work-item-lifecycle-closure.zh-CN.md)，不编造远端。下面每条命令都显式指向同一工作树。

还在等决定、想先留草稿时，执行 `ai-cockpit work-item new --repo "$repo" --id "$id" --mode code`。它保存的是**未就绪**框架，不授予权限。不需要草稿就跳过。事实和决定齐备后，用同一工作树、**同一 ID** 提交正式启动；已经执行过准备启动的工作项应走当前续办指引，不要换一套内容重跑启动命令。

下面的变量请替换为真实约定。其中 `project_check` 是负责人确认的完整命令，包含参数；`authority` 仅记录实际授权状态，填写它不能获得权限。

```bash
ai-cockpit start --prepare --repo "$repo" --id "$id" --deliverable repository_work \
  --intent "$intent" --goal "$goal" --scope "$allowed_paths" \
  --out-of-scope "$excluded_paths" --risk "$risk" --authority "$authority" \
  --acceptance "$acceptance" --verification "$project_check" \
  --required-evidence verification
```

核对生成的工作约定（Contract）、基线和检查命令。只有另有已批准的检查才重复加 `--verification`。项目校准不会替你填这条声明；省略时可能落到 Rust 默认命令，也可能没有检查。**等 Runtime 保存编辑前的检查点，并允许开始实施后再改。** 看到需要决策或缺证据时走下一节；命令成功退出不等于已获准。

<a id="continue-the-same-work-item"></a>

## 2. 继续原工作项：等待、请人决定、修复或接着做

先读 Runtime 的本次结果；不清楚时查同一工作项：

```bash
ai-cockpit work-item status --repo "$repo" --id "$id"
```

| 现在看到什么 | 下一步 |
| --- | --- |
| 准备启动已暂停，有续办指引 | 保留 ID。只补当前评审要求的内容，按指引续做启动检查或检查点，不重跑 `start`。 |
| `verification_pending`，没有要求人工决定 | 只收集 Runtime 当前准许的、已声明证据。不要补造批准，也不要报完成。 |
| 另一工作项仍占冲突槽位或执行资源 | 等待并查看持有者的状态。停止或归属说不清时，检查保留证据；不盲重试、不释放他人的租约、不要求一揽子批准。无关工作独立。 |
| 要求人工决定 | 把实际问题、证据和恢复条件发给有权人。评审请求、颜色、工具成功都不是批准。 |
| 原范围或检查已不合适 | 在越界改动或运行未批准命令前停下。可修订时保留 ID；手上有并行槽位时先按[暂停与精确释放规则](../reference/parallel-work-items.zh-CN.md)办理。用 `work-item amend --request` 及当前 Contract 摘要提交已获准的修改；不要手改生命周期证据。重新运行启动检查和受影响的验证，以新清单为准；需要时重新获取槽位。参见[修订字段与权限](../reference/contract-fields.zh-CN.md)。 |
| 某步失败，或不知道它是否生效 | 保留证据，查同一工作项的状态或结果。在原范围内修根因；只在当前获准时回到失败步骤。若 Runtime 要求显式恢复，走绑定当前证据的[恢复决定](../reference/command-workflows.zh-CN.md)，不要盲目重跑。实质范围、授权或基线确实改变时由负责人决定下一步，不私建无承接关系的新项。 |

代理使用同一份事实：通过 CLI 或 MCP `work_item_status` 查准确 ID。只把真正需要的决策呈现给人，不倾倒工具 JSON。详见[代理工作流](../reference/agent-workflow.zh-CN.md)和[命令与 MCP 参考](../reference/commands.zh-CN.md)。

## 3. 运行已声明的检查，交付可见结果

完成获准改动并在本地提交要检查的源文件。材料评审读取提交内容；`.ai/` 之外有暂存、未暂存或未跟踪改动时无法生成请求。生成记录由 Runtime 管理。针对这个提交查看材料并刷新启动检查：

```bash
ai-cockpit work-item material-review plan --repo "$repo" --id "$id"
ai-cockpit preflight --repo "$repo" --contract "$repo/.ai/work-items/active/$id.contract.json"
```

核对路径、发现和未知项。当前检查允许 `run_verification` 时，运行 **Contract 声明的检查**，不传 `--command` 或 `--args`。想先预览实际计划、不启动验证，可先用 `--plan-only`。根据验证结果决定是否执行 `finish`。

```bash
ai-cockpit verify --repo "$repo" --work-item "$id"
```

```bash
ai-cockpit finish --repo "$repo" --id "$id"
ai-cockpit work-item outcome --repo "$repo" --id "$id" --language zh-CN
```

把 `Outcome: 🟢` / `Outcome: 🟡` / `Outcome: 🔴` 作为本人可见的独立消息交付，也可用 MCP `work_item_outcome` 渲染。不能拿折叠的工具输出或原始 JSON 代替。讲清检查了什么、还有何未知、是否要人接手及下一步。`finish` 失败时保留原错误，也把已记录的结果展示给人。绿色只允许前进到当前获准步骤：**可评审不等于可合并，检查通过不等于批准或关闭。**

## 4. 按适用流程关闭，不代替人批准

练习可以在交付可见结果并标出待决事项后结束。若要交付普通改动，只有 Runtime 准许才运行 `ai-cockpit archive --repo "$repo" --id "$id"`；把归档与[有权人实际作出的关闭决定](../reference/work-item-lifecycle-closure.zh-CN.md#record-authorized-close)提交后，再通过团队现有的评审 PR 或 MR 交付。不要照抄一个批准，不根据本地检查推断已合并或已清理。

无远端时按[普通本地流程](../reference/work-item-lifecycle-closure.zh-CN.md#普通本地流程)；若 Contract 明确绑定外部资源，按[外部资源绑定流程](../reference/work-item-lifecycle-closure.zh-CN.md#外部资源绑定流程)。顺序和证据均以对应参考为准。保全证据的唯一副本。

[快速开始](README.zh-CN.md) | [English](first-work-item.md) | [日本語](first-work-item.ja.md)
