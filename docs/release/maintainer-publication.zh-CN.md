---
author: Ray
title: "维护者发布手册"
description: "供维护者查看：如何核对源码、预演、正式发布并复核公开制品。"
audience:
  - maintainer
status: current
authority: canonical
verificationGate: docs_acceptance
capabilityClaims:
  - release_distribution
---

# 维护者发布手册

[English](maintainer-publication.md) · [日本語](maintainer-publication.ja.md)

## 维护者流程

### 工作分支和发布分支

工作分支的普通 CI 通过后合并到 `main`，再清理已合并的分支。从更新后的基线切出独立发布分支，全量新跑 Release 验证；发布特有的问题在该分支修复并重验。确认公开版本与下载后，把修复合回 `main`，清理发布分支。保留 PR、标签和发布记录。

### Outcome 展示

如何阅读结果摘要或查看完整审计记录，见[Outcome 报告](../reference/outcome-report.zh-CN.md)。

### 并行验证

独立验证节点和 CI 作业只有在输入身份不可变、没有生产者与消费者依赖、输出隔离且资源受限时才可并行。工作项生命周期和共享状态写入保持串行。

提供方报告 `immutable: false` 时，须核对标签、其指向的提交、清单、校验和、制品摘要和验收回执。失败的标签必须保留。

### CI 质量门与 Runtime shadow 边界

以已登记的门禁清单为准。开发 CI 按候选的真实差异运行受影响检查；影响无法确认时保守扩大。Release 重新执行所有必需检查，不复用 CI 结果。两条路径的回执都绑定被测源码和有序的门禁 ID。详见 [CI 与 Release 证据](../reference/ci-release-evidence.zh-CN.md)。

`.gitattributes` 从 source
archive 排除 `.ai` 与生成目录，同时保留 Cargo 源码和 lockfile。

`cockpit-runtime-shadow-policy --execute` 的回执标明同一次路线作业已验证的 Runtime 及
`verify --command git --args version` 的冒烟结果，不证明所选仓库 profile、Work Item
证据或影响图已完成验证。PR 阶段，归档 Work Item 的文档提升和状态一致性检查需要合并后同步
的记录，因此标为 `not_applicable`（`deferred_until_synchronized_main`）；其余选定门禁仍执行。

Rust 源码包不复制参考项目的 `Makefile.ai`。发布使用 `.gitattributes` 保留的 Cargo
源码和锁文件构建。

### 发布候选版本

#### 类型化 ReleasePlan 边界

每次 dispatch 由可信工作流的 Rust 解析器生成类型化 `ReleasePlan`。计划绑定源码、适用的治理证据、允许的阶段和 `planDigest`。后续 job 不能把预演提升为发布或关闭工作项。

| Dispatch 路线 | 证据和执行边界 |
| --- | --- |
| 工作项治理下的全平台发布（`normal_release`） | 使用 `publish_candidate=true`，指定 `work_item_id` 或 `contract_path`。选定工作项必须有 `resourceContext`、Contract 和生命周期交接证据。构建五个平台，候选验收完成后才可发布。 |
| 干净源码预演（`source_only_preview`） | 指定 `source_only_preview=true`、`to_tag`、`source_only_pull_request` 和 `source_only_ci_run`，不打开发布。核对准确的已合并 PR 和成功的常规 CI，为五个平台原生构建、打包并绑定 SBOM，再分别实测归档安装。不要求创建 tag，不聚合公开发布包、不发布、不关闭工作项。 |
| 干净源码全平台发布（`source_only_release`） | 使用 `publish_candidate=true`、同一份准确的已合并 PR 和 CI，以及已绑定到该源码的 annotated `to_tag`，不打开预演。不传工作项或 Contract，不执行工作项关闭；仍需候选验收和发布后公开验证。 |
| macOS 单目标 | `stage_intel_candidate=true` 或 `stage_apple_silicon_candidate=true` 只产生对应架构的候选，不发布、不关闭。满足适用工作项证据后，`publish_intel_candidate=true` 是唯一由该工作流提供的单目标发布入口。不可组合这些开关。 |
| 公开资产验收与恢复 | `post_release_acceptance` 绑定此前发布的交接记录，不重建、不重新发布；`close_only` 使用先前成功的回执。`independent_public_acceptance` 核对已公开的版本对，不发布、不关闭工作项。 |

#### 干净源码发布

Rule ID: `release.clean-source`

没有发布工作项、要从已审查的准确源码发布时，走这一条。证据不齐或没有发布权限，停在创建标签之前；不要套用下面的工作项流程。

干净源码路线需要有权限的发起者，以及与实际经过验证的源码精确绑定的托管平台证据；不能混用工作项、Contract、恢复、复用 run 或单目标输入。`from_tag` 使用上一个稳定公开版。只有已确认的首次全平台发行及其预演可省略。本工作流没有基于旧历史的发布入口；兼容旧证据不等于授权发布 tag。

1. **先核对源码，不打标签。** 准备准确的源码提交、已合并的 PR、已通过的常规 CI 记录和拟用标签。只读预检报告版本、目标平台、标签冲突和执行计划，不构建、不打标签、不发布、不授予权限。
2. **不打标签，先做预演。** 按上表的干净源码预演路线执行。检查五个平台的原生包与 `ai-cockpit-preview-native-install-*` 回执。回执绑定源码、归档、SBOM 和可执行文件，并确认从归档安装后能在新 Git 仓库执行 `attach` 和 `status`。这不验证公开下载或 Homebrew tap；正式 Release 独立全量执行，不复用预演结果。
3. **预演通过后，才由有权的人打标签并正式发布。** 维护者或管理员创建不可变的附注标签，再从默认分支运行正式的干净源码发布。解析器会复核标签、发起者权限、CI 和源码。严格质量门禁、五平台原生验证、SBOM、哈希、安装和公开验收都不能省略。

#### Work Item 受管派发

下面的命令只适用于**工作项治理下的全平台发布**。审查合并后先同步默认分支，再把准确的候选提交绑定到新建的 annotated tag，推送后才 dispatch。不要用 `gh release create`，它可能在验证前创建 Release 或 lightweight tag。

```bash
: "${TO_TAG:?set the reviewed candidate tag}"
: "${WORK_ITEM_ID:?set the reviewed Work Item ID}"
git fetch origin main --tags
git tag -a "$TO_TAG" -m "ai-cockpit $TO_TAG"
test "$(git cat-file -t "$TO_TAG")" = tag
test "$(git rev-parse "${TO_TAG}^{}")" = "$(git rev-parse HEAD)"
git push origin "$TO_TAG"
gh workflow run release.yml --repo OWNER/REPOSITORY --ref main \
  -f from_tag="${FROM_TAG:-}" \
  -f to_tag="$TO_TAG" \
  -f publish_candidate=true \
  -f work_item_id="$WORK_ITEM_ID"
```

仅推送 tag 不会发布。正式发布会拒绝缺失的 tag、lightweight tag 或与候选不匹配的 tag。工作项路线核对治理证据，干净源码路线核对准确的合并 PR 和 CI。不要移动或复用失败的 tag。

Intel 单目标发行要求没有既有 Release 的 annotated tag，以及带 Intel 归档的最近稳定公开版。发布前验收 Intel 原生安装与 N−1，关闭前核对公开安装和升级证据。公开资产只包含 Intel 归档、SPDX SBOM、清单和校验文件；全局 latest 与通用 Homebrew tap 不变。离线生成单目标预演包是另一路线，不授予发布权限。

#### 打 tag 之前的候选预检

本节命令用于由工作项治理的候选。干净源码候选使用上面的工作流预演。

tag 会冻结发布源码：workflow 读取 tag 的 peeled commit，失败的 tag 永久保留。因此在执行 `git tag -a` **之前**，先对候选
提交运行发布候选预检：

```bash
cargo run --locked -p cockpit-cli --bin ai-cockpit -- __candidate-preflight --repo . --candidate <finish commit> \
  --work-item <WI> --to-tag vX.Y.Z --gate-plan-bin <Runtime> [--archive <archive commit>]
```

路由选中 runtime-shadow 门禁时，可以在同一个 Rust 命令中显式指定检查器：追加
`--runtime-shadow-policy-bin /absolute/path/to/cockpit-runtime-shadow-policy` 和
`--runtime-shadow-policy-sha256 <可信构建的 SHA-256>`。二进制文件和摘要须来自同一次可信构建。
本地调用不验证托管制品的来源。

`__candidate-preflight` 还会拒绝工作区软件版本（以及 `Cargo.lock` 中的工作区包）与目标 tag 不一致的候选，因此针对 `vX.Y.Z` 的结论必定对应携带 `X.Y.Z` 的候选。

预检先等待仓库前置检查通过。仅当依赖允许且有多个可用 CPU 时，会把独立的前置检查和工作流回归依次放到同一条并行线路，与其他候选检查重叠执行。命令、失败阻断、超时和报告顺序不变。

该工具不会创建、移动或删除 tag，也不会写入仓库。它报告 tag 状态（`absent`、已绑定到候选的 `bound`，或指向其他提交/为
lightweight tag 的 `reserved`），按 manifest 原样运行轻量 gate，列出未运行的重型 gate（它们仍在 `source_quality` 中运行，
此处不作任何声明），并在提供 archive 提交时检查 finish 到 archive 的转换。它还会运行 `source_quality` 最先执行的 Contract-aware gate（声明的范围、评审与路由）：变更路径超出声明范围会阻断整个发布。范围只能用 `work-item amend` 修正，checkpoint 之后需要明确的人工评审，archive 之后则无法修正；因此应在启动时把该 Work Item 自身的文档投影声明在范围内，并在提交内容之后、验证之前立即运行预检。候选一旦变更，其验证证据即失效。应在 Work Item
仍处于 active 时修复：用 `retry` recovery 决定重新打开（仅限 archive 之前的 `checkpointed` 或 `finish_ready`），重新验证、
重新 finish，再运行预检。archive 并推送 tag 之后源码即被冻结；peeled commit 不是修复后候选的 tag 继续保留，下一个候选
递增一个 patch 版本。没有 provider Release 的 tag 是未发布的保留候选，不是安装基线。

#### 后续 candidate 的制品绑定 SBOM 策略

SHA256SUMS 涵盖各压缩包及其目标平台 SBOM。每份按目标命名的 SPDX 2.3
文档保留 dependency scan，并增加一个 release-archive Package 与一个 release-binary File。
`DOCUMENT DESCRIBES` 该 Package，Package `CONTAINS` 该 File；两个节点都携带从实际 staged
archive 与其中 executable member 计算的非零 SHA-256。错误的 target、version、文件名、digest、
节点数量或关系会在 candidate 聚合前失败。source dependency scan 或 SBOM 文件名本身绝不等于
adopter acceptance。

全平台公开资产包括每个目标的归档和 SBOM，以及 `release-manifest.json`、`ai-cockpit.rb` 和 `SHA256SUMS`。单目标资产不含 Formula。清单绑定其列出的目标制品；`SHA256SUMS` 按文件名稳定排序，每个归档、SBOM、清单及随附的 Formula 各记录一次。最终来源证明覆盖公开资产，包括 `SHA256SUMS`。
额外的 build-named SBOM、其他 orphan publishable 文件、重复或
缺失的 checksum entry、digest 不匹配都会 fail closed。现有 staged/public adopter acceptance
与 attestation gates 仍位于该验证之后。

### macOS 的 Homebrew 发布验收

目标命令是 `brew install xinglun/tap/ai-cockpit`。完成当版公开安装验证前，只在读者页保留占位，不写入待验命令。发布负责人须让这条原样命令在未预先添加项目 tap 的干净受支持 Homebrew 环境中可用，并在 Apple Silicon 和 Intel 上用实际公开的获批版本验收。核对 Homebrew 找到的是正确公式，安装的程序报告的是批准的版本；保存绑定实际公开包、平台和安装的回执。只生成公式、上传、用本地包安装或只在已配置 tap 的机器上成功都不算通过。任一平台未通过，就不宣告 macOS 安装路线通过。

这项检查在公开之后进行。外部目录能否解析目标命令，不作为源码 CI 或首次生成发布制品的前置条件。

### 发布后 adopter 验收

发布前，`staged_adopter_acceptance` 把下载的 candidate archive、manifest 与 checksums
绑定到 source `HEAD`，执行规范 adopter lifecycle、isolation checks 与 cleanup proof。
同一台 Linux runner 上，另一个分片验证从上一公开 Release 升级到该 staged target。
两路均须完成才能发布。其 receipt 记录 `stagedCandidate: true` 和
`releasePublished: false`，不会改写 provider Release truth。

持久化 adopter acceptance 基线：`aarch64-apple-darwin`。每个公开版本均须以持久化在仓库中的公开二进制验收回执建立该基线。

验收当次发布时，托管 Linux（`x86_64-unknown-linux-gnu`）和 Apple Silicon（`aarch64-apple-darwin`）各自需要与该目标对应的验收回执。

```bash
"$COCKPIT_RELEASE_BIN" adopter-acceptance \
  --repository OWNER/REPOSITORY \
  --tag 'v<version>' \
  --target aarch64-apple-darwin \
  --output ./release-adopter-acceptance
```

harness 只下载指定的公开 Release，按 SHA-256 固定解压后的 binary，创建隔离的 Cargo adopter，执行
attach/profile/Agent doctor，保持 `first-adopter-smoke` 为 `not_ready`，验证 Work Item lifecycle 和 evidence reuse，
并生成 `acceptance.json` 与 `SHA256SUMS`。它不会使用 workspace 或本地 Runtime binary。发布后验收失败时仍记录
`releasePublished: true` 和 `adopterAcceptance: failed`，不会重写已发布的 Release。第二技术栈覆盖属于后续独立 Work Item。

这份发布后 receipt 的 lifecycle close 必须是完整的结构化 Human Decision。harness 要求记录 actor、authority source、reason、evidence reference、policy reference、决定时间和 resume condition；它会把常规且非符号链接的 `.ai/decisions/<work-item>.close.json` 复制到验收 artifact，并生成包含 adopter `repositoryId`、Work Item ID、决定摘要和校验结果的 binding record。缺失、foreign、字段不完整或 identity 不匹配的 close receipt 都会 fail closed；不会把已发布的 Release 改写成未发布。

在旧 Work Item 和新 Work Item close 之前，harness 都必须执行 Runtime 的资源收尾边界：`finalize-plan` 在 verification 之前绑定 fixture 的 branch/worktree context。归档之后，harness 提交 fixture branch 上的归档记录，将其 fast-forward 到幸存的 control worktree，删除精确的 fixture branch 与 worktree，然后用 `disposition: deleted` 的 `finalize` 与 `finalize-verify` 记录结果。这不是装饰步骤；保留资源时 `close` 必须 fail closed。

在验收 receipt 输出最终确定后，成功、失败和中断路径都会只清理经过校验的临时 `run_root`。
`cleanup.json` 以及 `acceptance.json` 中的 `cleanupState` / `cleanupError` 记录清理结果。清理失败时必须
fail closed：进程以非零状态结束，receipt 变为 `adopterAcceptance: failed`，但 `releasePublished` 保持
`true`，不会把已发布的 Release 改写为未发布。
target 与 platform 始终显式记录；选择 Linux x86_64 target 时也遵循同一验收基线。

N-1 harness 只有在升级验收和清理都通过时才返回零；未设置的退出状态不会被当作成功。

隔离 receipt 包含文件、目录、symlink、metadata 与 digest 的 typed before/after manifest。HOME 和
XDG_CONFIG_HOME 是禁止写入的 root；TMPDIR 与 CARGO_HOME 明确分类为允许 Runtime 写入的 root，相关写入
会被记录，不会被误认为全局配置写入。

公开和 N-1 harness 都会在进入隔离环境前解析宿主机的 `RUSTUP_HOME` 与 active toolchain，显式传入
`RUSTUP_TOOLCHAIN`；无法解析时拒绝隐式下载 Rust toolchain。

为避免发布后遗漏配置或文档版本，manifest 驱动的 strict repository gate 会运行 Rust `cockpit-cli` 版本一致性
预检，校验三种语言的入口和当前 archive 示例。发布后，Rust `cockpit-release` 检查会校验公开 Release 的
manifest 与 asset 名称。历史 N-1 引用会明确保留，不会被误认为当前基线。

CI 和 release workflow 中的 action 都固定到完整 commit SHA；其中基于 Node 的 action 使用官方稳定的
Node24-compatible 基线。`cockpit-action-runtime-policy` 会同时检查两个 workflow，发现旧 ref、未固定
ref 或缺少必需 action 时 fail closed。今后更新 action runtime 时，必须同步更新该 policy 与本节说明。

#### N-1 schema 迁移验收

使用上一公开版本和待验版本。schema 相同时，harness 在验证兼容性后记录 `migrationState: not_required`。

在 Linux 或 macOS 上运行预构建的辅助程序。Windows 本地盘使用 `cockpit-release.exe adopter-upgrade-acceptance`，目标为 `x86_64-pc-windows-msvc`，清理回执使用带类型标记的 Win32 目录身份。旧 Git Bash 清理回执须使用生成该回执的原版本 Git Bash 升级工具恢复。

```bash
cockpit-release adopter-upgrade-acceptance \
  --repository OWNER/REPOSITORY \
  --from-tag "${PREVIOUS_RELEASE_TAG:?set the verified predecessor tag}" \
  --to-tag 'v<version>' \
  --target aarch64-apple-darwin \
  --output ./release-adopter-upgrade-acceptance
```

它证明旧 adopter 检测、审查门控迁移、历史字节保持、继续运行以及隔离的
repository/runtime identity。这是发布后 evidence，不能用源码构建替代，也不能改写
Release truth。迁移验收 artifact 与 adopter 安装路径分开维护。

所选 Runtime 必须支持迁移 harness 所需的回执字段。

发布前 staged N-1 分片 使用公开 N-1 archive 与 staged candidate archive，不使用源码构建
或任意 verification command。发布交接后，`adopter_acceptance` 在同一台 Linux runner 上
独立运行公开版安装与升级，并各自保留证据。独立公开版验收只执行升级。
正式全量发布的 `from_tag` 必须与 provider API 查得的紧邻稳定公开版
一致，排除草稿和预发布。只有确认是首次发布时才可省略，并记为 `adopterAcceptance: not_applicable`。
独立测试更早的版本对只使用已公开的制品，不计作正式 N−1，也不发布或关闭 WI。验收失败也会上传 `acceptance.json`、各步骤 JSON/stderr、两个 Runtime
identity 记录和 `SHA256SUMS`。

发布流程明确分离两种身份：不可变 tag 及其 peeled source commit 标识产物，
workflow dispatch commit 标识编排代码。流程在昂贵操作前将本地 tag 与远端
peeled tag 校验一致，并记录两种身份；不能要求二者相同，也不能改写已有 tag。

CLI 和 MCP 的 `verify` JSON 会输出 `runtimeVersion` 与 `runtimeDigest` 这两个 Runtime identity fact。
发布后 acceptance harness（不是 Core 自身）必须在接受 Release evidence 前，将它们绑定到公开下载的 binary；
在 harness 之外使用这些 JSON 时，比较责任属于调用者。

[Linux 与 Windows 公开包核验](maintainer-package-verification.zh-CN.md)
