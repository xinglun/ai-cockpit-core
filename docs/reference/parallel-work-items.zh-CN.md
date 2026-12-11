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
