# 变更计划独立审查: linux-test-fixes (第一轮, 计划)

审查者: 独立的 AI 代理, 未实现本变更。基线 e27109b9762ac564fd598d7f1db5b7fe27bd26e2, 原型 ae5423f9293192873c2ef1f95cd2d70af74c448f (早于计划, 位于旁支)。

## 结论

- 按现状 (摘要 `62cb664d7306b4376afab7c02a45af1a3356ce0ce2917f6ace6e70eba629dcbb`): **拒绝**。
- 仅从 `paths` 删除 `crates/cockpit-repository/tests/collaboration_admission.rs`、其余字节不变的计划: **接受**, 摘要 `f0c57f349c85391803c09ffe680d498ad5347bb28dd2b673584e3fa93790ce9d` (在仓库外的副本上计算, 与原文件仅差该行)。若另有任何改动 (包括 requirement 措辞), 本接受无效, 需重新审查。
- 接受附带内容条件 (第二轮核对): 见"原型必须改动之处"。

## 拒绝理由

计划纳入 `collaboration_admission.rs` 的依据 (同类根因: 宿主 Git 过滤器) 不成立。

- 在 Linux 容器中, 基线 e27109b 配置全局 LFS 过滤器, `shared_outcome_projects_composition_cleanup_and_actual_reuse` 通过 (无过滤器时也通过); 同一环境下 `hosted_archive` 对照测试失败, 证明过滤器确实生效。
- 本地已有的一次 Linux 全量日志 (会话临时目录 ws-linux.log, 非本人生成, 其版本未核实) 中, 该测试的失败是 `composition_cleanup_deferred`: 读取 `/proc/<pid>` 文件描述符时 Permission denied, 与 Git 配置无关。
- 托管日志 hosted.log 在 lib 测试失败后即停止, 没有任何集成测试的结果。

守卫要求 `paths` 中每个路径都必须实际变化, 而"先计划"要求计划形状与最终一致, 因此现在删掉比第二轮再处理便宜。原型在该文件上的改动没有削弱断言, 但没有证据支持它。

## 根因判断

| 项 | 判断 | 证据 |
|---|---|---|
| 收据索引锁只靠关闭释放 | 正确, 是产品缺陷 | 独立小程序: 有重复句柄时仅 drop 原句柄, 另一句柄 try_lock 返回 would block; 加锁后的各返回路径在原型中都由 Drop 显式 unlock。仓库内已有同样写法 (ScopeAttemptLock 等) |
| 中断发布类恢复测试 (lib) | 正确 | 基线在 Linux 上复现失败; 托管日志逐字节比较显示差异仅为 Summary 多出 processCleanup 记录和 updatedAt |
| `interrupted_first_verification_recovers_at_the_normal_entry` | 同类根因, 成立 | 托管通过, 本地基线失败: Outcome 的 usage cutoff 取自 Summary updatedAt, 验证跨秒即不同 |
| 缓存漂移回退测试 | 正确 | 基线复现; Contract 有 baseRevision 时冻结计划要求 `request.base_commit` 相等 |
| 归档证明类 (hosted_archive 2 个; status_projection 3 个) | 正确 | 带过滤器时基线失败, 原型通过。hosted_archive 在 macOS 与 Linux 验证; `ordinary_archive_governance_reports_missing_records...` 在 macOS 与 Linux 验证基线失败; 另两个 (`archive_gate_verifies_local_pending_finalization...`, `..._keeps_the_selected_successor`) 只在 Linux 上基线失败 |
| collaboration_admission | **不成立** | 见上 |

## 是否削弱或跳过

- 产品拒绝逻辑 (任何已配置的 filter 即拒绝) 未改动。hosted_archive 新增的 tripwire 断言加强了对拒绝的覆盖。
- 子进程隔离: 用 `--exact` 重跑并要求输出 `running 1 test`, 名称写错会失败而非静默通过; 所涉测试均无 `#[ignore]`。
- `ordinary_archive_governance_...` 现在还会去掉托管事件环境变量 (requirement 只提到 Git 配置和记录内容)。我在 macOS 上用 `GITHUB_ACTIONS=true` 分别跑隔离与不隔离两种方式, 都通过。不视为削弱, 但属于未写明的测试条件变化。
- 恢复测试: **原型有实际削弱。** 原来证明"恢复后记录等于验证开始前", 现在只与子进程在发布前拍下的副本比较。若验证阶段改坏了 evidence、outcome、task-report 或 Summary 的其他字段, 不再能发现。

## 原型必须改动之处 (内容条件, 均在已列路径内)

在 `recovery_retry_consumption_tests.rs` 中, 父进程在启动子进程前照旧读取记录, 并断言子进程的发布前副本与之相比: evidence、outcome、task-report.json、task-report.md 的存在性与字节一致; Summary 只允许 `processCleanup` 与 `updatedAt` 不同。适用于用该副本替换了原快照的三个测试。如果实际还有其他合法差异, 应逐字段列明, 不得整体忽略。

其余原型内容可作为计划设计采用。原型提交不是计划提交的后代, 不能直接合并或 cherry-pick 保留原提交, 须在计划提交之后重新提交。

## 路径与义务

- 删除上述一行后, 9 个路径与原型所需改动一致。`lib.rs` 只增加 `cfg(test)` 模块声明。
- `physical_witness` 种类合适: 断言的是操作系统锁语义, 证据文件含该测试。局限: 测试只见证包装类型, 不见证两个调用点使用了它 (两处都删掉时只能靠 dead_code 告警发现)。
- 不欠 Verus 义务: 没有纯规则改动, 列出的路径没有被形式化根以 `#[path]` 引用。不欠 Permit 义务: 该锁包装不授予任何权限。其余 `not_required` 理由如实。
- `configuration-reference-inventory.json` 新增行: `ssot_projection_boundary` 在原型上 11 项通过。

## 同类锁点暂缓

可以接受。`coordination_store.rs` (`.lock` 有超时重试, `.composition.lock`)、`core_source_coverage.rs` (拿不到锁即视为无结果)、cockpit-agent 两处 (安装锁有重试; outcome dispatch 锁无重试, 可能误报"正在检查中") 在最坏情况下是拒绝或未命中, 不放行任何动作。此决定目前只写在本报告中, 计划文件未记录; 我没有对全仓库锁点做穷尽审计。

## 产品层面的遗留事实

本计划只让测试不受宿主配置影响。真实用户若全局配置了 Git LFS, `proves_local_unfinalized_checkout` 与归档治理读取仍会拒绝。这是另一项产品决定, 本计划不解决也不声称解决。

## 执行过的检查

- 重新计算计划摘要, 与所给一致。
- 通读原型 diff (10 个文件) 及相关产品代码、hosted.log 的 5 个失败。
- macOS: 基线上 hosted_archive 两测试 (干净 HOME 通过, LFS HOME 失败); `status_projection` 的 `archive_and_lineage::` 带 LFS, 基线 24 过 1 败, 原型 25 过; `cargo fmt --all --check` (原型) 通过; `ssot_projection_boundary` 通过。
- Linux (docker, rust:1.100.1-bookworm, x86_64, 非 root, git 2.39.5): 基线复现 4 个恢复/回退 lib 失败; 原型带系统级 LFS 过滤器跑 7 个目标 lib 测试全过; 基线与原型的 3 个 status_projection 目标测试; 基线的 collaboration 测试。
- 所有运行都在会话临时目录的克隆上进行; 仓库内只写了本报告。

## 未执行与缺口

- Linux 上没有跑完整的 lib 或工作区测试 (lib 全量运行过慢, 中途停止, 无结果)。
- Windows 未运行; clippy 未运行; 未在托管 CI 上运行; 未运行守卫对最终内容的判定 (第二轮)。
- 原型上的 collaboration 测试未运行。
- 新增锁测试未做删除 unlock 的变异运行, 只用独立小程序 (macOS) 证明了语义。
- ws-linux.log 中的其他失败 (cli、gate 等) 不在本次范围, 未分析。
- 守卫的既有局限不变: "先计划后改动"可被伪造, 本例原型确实早于计划 (requirement 已如实写明); 验收块为自我声明。

# 第二轮: 内容验收

计划提交 827673b (接受的计划摘要 f0c57f34…), 实现提交 643ca30。

## 结论

**接受**。决定摘要 `b1248e10edc44034a4e7c15a53319f068939dc3f3d6bc46a594103896bf3a019` (重新计算, 一致)。审查者: `independent AI agent that did not implement the change`。

## 核对

- `contents` 中 9 项的模式与对象 ID 与 643ca30 的树一致; `collaboration_admission.rs` 相对 e27109b 未改动。
- 与原型 ae5423f 相比, 上述 9 个路径中只有 `recovery_retry_consumption_tests.rs` 不同, 差异即比较条件。
- 比较位于 `exit_record_process`: 子进程启动前读取五个记录, 与子进程在验证之后、发布之前拍下的副本比较; 除 Summary 外要求存在性和字节一致, Summary 只忽略 `processCleanup` 与 `updatedAt`。所有调用者使用同一个 `WI-PUBLICATION-EXIT`, 与比较中写死的标识一致。
- 非空洞性 (Linux 变异运行): 在子进程验证之后、拍副本之前向 Summary 加一个字段, `recovery_retry_consumption_tests` 为 24 过 6 败; 其中 5 个失败于新断言, 包括点名的三个测试 (`process_exit_selects_only_committed_verification_outcomes`, `interrupted_first_verification_recovers_at_the_normal_entry`, `interrupted_report_set_selects_one_complete_generation`) 以及 `registered_provider_requires_committed_verification`, `unfenced_verification_records_stay_out_of_git_inventory`。
- 守卫判定 (在仓库外克隆上模拟提交): 仅加决定的工作副本内容时拒绝 (缺接受); 加接受块后通过, 9 个变更源, 无违规, `enforcement: process_only`; 再把基线推进到该提交后仍通过, 0 个变更源。

## 缺口

- 第 6 个失败 `fresh_receipt_with_unchanged_summary_recovers_after_process_exit` 不经过新比较, 未改动; 在未变异的 643ca30 上单独运行同样失败 ("no single-file publication observed in three real clock windows"), 当时机器负载约 30。它依赖同一时钟秒内完成, 判断为既有的负载敏感测试; 未在基线上对照运行。实现者报告的 Linux 全量 lib 结果 (657 过, 0 败, 5 忽略) 中它通过, 该结果和 macOS clippy 是实现者提供的, 我没有复跑。
- 实现者的 macOS lib 与 status_projection 运行在本结论时尚未完成, 不计为通过。
- 变异只覆盖 Summary 分支, 未对其他四个记录分支做变异。
- 忽略整个 `processCleanup` 字段, 因此验证阶段若丢失既有进程记录, 此比较发现不了。符合所定条件, 作为局限记录。
- Windows 未运行; 未在托管 CI 上运行。第一轮列出的其他缺口仍然有效。

## 基线推进的接受条件

无需再审一轮, 当且仅当提交 X 满足下列全部条件时, 接受基线 `revision = X`, `tree = X^{tree}`, `previous = e27109b9762ac564fd598d7f1db5b7fe27bd26e2`:

1. X 只有一个父提交 643ca30。
2. `git diff --name-only 643ca30 X` 恰为 `tests/ci/guardrail/decisions/linux-test-fixes.json` 和本报告。
3. 决定内容等于审查时的工作副本 (摘要 b1248e10…) 加接受块: reviewer 如上, `independentOfImplementer: true`, `contentDigest` 为该摘要, `report` 为本报告路径。
4. 本报告在本节之后没有再改动。
5. 守卫对 X 的判定无违规, 且尚在进行的 macOS 运行没有出现归因于本变更的失败。

`baseline.json` 的 `acceptance.contentDigest` 填 `X^{tree}`, `report` 可指向本报告。任何源文件或决定内容的变化都使本接受失效。
