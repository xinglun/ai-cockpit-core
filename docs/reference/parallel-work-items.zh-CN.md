---
author: Ray
title: "并行 Work Item 边界"
description: "设置受工作范围约束的并行上限，并从原工作树恢复保留的槽位。"
audience: [adopter, maintainer]
status: current
authority: canonical
verificationGate: docs_acceptance
---

# 并行 Work Item 边界

同一个 Git 仓库内已接入的关联工作树共享容量，并按实际持槽者记录的范围检查冲突。释放需要回到原工作树，并使用精确的 lease ID。旧工作树本地 lease 不会自动迁移、删除或忽略；无法验证时保留记录，恢复原工作树和证据后再试。独立 Git 仓库的槽位互不阻挡。

升级后启用并行槽位前，先停止同一仓库的旧版 Runtime。旧版不会使用这把共享锁，在仓库 schema 未变时仍可通过兼容检查。因此，即使当前清单完整，也不能证明混用版本时配额安全。无法确认的历史占用不自动回收。

并行执行由 Contract 明确授权。可用 `work-item boundary --repo <path> --id <id> --file <boundary.json>`
写入可选的 `concurrencyBoundary`，包含 `implementationPaths`、`generatedEvidencePaths`、
`verificationOutputPaths`、`serializedProjectionPaths`、`reason`、`schemaVersion` 和 `maxWorkers`。
既有 intelligence sidecar 继续声明 depends/conflicts/parallelizable；Contract 边界与 sidecar 必须一致且
所有路径类别都要保守比较。缺失、格式错误、绝对路径、父路径或无法判定的 glob 都会序列化并 fail closed。
`maxWorkers` 是 repository-local slot 容量，与单次 `verify --workers` 不同。

使用 `work-item slot acquire|release|list --repo <path>` 管理 Git 共享目录中的绑定 lease。
lease 包含 repositoryId、workItemId、slot 和唯一 leaseId，没有自动过期；不同 repository 的状态完全隔离。
MCP 的 `work_item_parallel` 提供同样的 `inspect`、`acquire`、`release`、`list` 操作。

槽位记录被隔离时，CLI 和 MCP 的 `inspect` 仍展示已验证的槽位记录，并将
`parallelSlotInventory.status` 标为 `quarantined`。不完整清单不能授权取得槽位或归档。
应保留损坏记录，恢复已验证的原始槽位凭据，再重试。

取得槽位时会与当前持有槽位的 Work Item 重新比较，不因仅等待的 Work Item 阻塞无关工作。
声明的依赖只有在其归档证据与明确批准的 Close 完整绑定后才算完成，不能借用前驱权限。
已有槽位时要调整 Scope，请先确认暂停该 Work Item，用原 leaseId 精确释放，再修改原 Work Item；
如果修改已有治理绑定的并行边界，请使用正式 Contract amendment，之后重新检查和取得槽位。

受保护的 Work Item 需要自身当前有效、明确批准的 `reserve_parallel_slot` 动作，
以及请求中准确绑定的 caller。取得槽位不授予改写源码的权限，也不能借用其他 Work Item 的授权。
撤权后不能取得新槽位；旧 lease 保留，可用原 ID 精确释放。
取得或声明槽位不会顺手修复待提交记录：请检查同一 Work Item，
在当前授权允许时，到原验证记录或 finish 入口继续恢复。

## 组合验证接手

```mermaid
flowchart LR
  F["已观察的占用方、具体尝试、占用证据"] --> H["同一处接手判定"]
  H --> CLI["CLI"]
  H --> MCP["MCP"]
  H --> O["占用方的 Outcome"]
  CLI --> G["原生 HCI 门禁与 Verus"]
  MCP --> G
  O --> G
```

A 仍持有冲突的组合验证时，B 会看到谁占用、结束后该查哪个 Outcome，
当前不用人接手。如果 A 的调用已结束，却拿不到确切的停止和清理证据，
请查看 A 保留的证据。请人查看不等于真人批准；任何恢复动作仍须遵守原授权，
证据不足时不得自动放行或重试。
如果停止与清理已有确切证据，仅剩占用文件不需要再请人查看。

CLI、MCP 的阻断响应和 A 的 Outcome 共用结构化 `custodyHandoff`。
B 没开始执行，因此这次拒绝不是一次执行 Outcome。无关 C 可继续，不会收到 A 的
接手提示。Linux 原生门禁检查这些真实入口；Verus 验证共同规则，不替代进程测试。
日常 CI 按影响选跑，正式 Release 仍全量执行。
