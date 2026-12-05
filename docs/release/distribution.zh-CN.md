---
author: AI Cockpit maintainers
title: "发布与分发"
description: "Release procedure reference; source install only until a real provider release exists in this repository."
audience:
  - adopter
  - maintainer
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
capabilityClaims:
  - release_distribution
keywords: [ai-cockpit, installation, release, homebrew, mcp]
---

# 发布与分发

> 仅有源码时，请使用 README 中的源码安装步骤。以下命令需要已经发布的制品，请将 `OWNER/REPOSITORY` 替换为已核实的仓库。


## 对应源码版本的安装示例

以下示例对应源码版本 v2.0.0，不声明已经发布或通过验证。使用公开归档前，请用 SHA256SUMS 核对清单与压缩包。清单列出目标平台、文件名、字节数和 SHA-256 摘要。

v2.0.0 的 schemaVersion 2 清单列出以下五个归档。

| Target | v2.0.0 归档示例 |
| --- | --- |
| Apple Silicon macOS | `ai-cockpit-v2.0.0-aarch64-apple-darwin.tar.gz` |
| Intel macOS | `ai-cockpit-v2.0.0-x86_64-apple-darwin.tar.gz` |
| Linux ARM64（GNU） | `ai-cockpit-v2.0.0-aarch64-unknown-linux-gnu.tar.gz` |
| Linux x86_64（GNU） | `ai-cockpit-v2.0.0-x86_64-unknown-linux-gnu.tar.gz` |
| Windows x86_64 | `ai-cockpit-v2.0.0-x86_64-pc-windows-msvc.zip` |

安装前，Apple Silicon macOS 命令会检查 release-manifest.json 是否属于 v2.0.0，以及是否列出 aarch64-apple-darwin archive。随后，它会将 archive 实测 SHA-256 与清单及 SHA256SUMS 中的值进行比较。需要 curl、Python 3、shasum、awk、tar 和 install。

~~~bash
set -eu
version=2.0.0
tag="v$version"
release_url="https://github.com/OWNER/REPOSITORY/releases/download/$tag"
asset="ai-cockpit-$tag-aarch64-apple-darwin.tar.gz"
tmpdir="$(mktemp -d)"
trap 'rm -rf "$tmpdir"' EXIT
cd "$tmpdir"
curl -fL "$release_url/$asset" -o "$asset"
curl -fL "$release_url/SHA256SUMS" -o SHA256SUMS
curl -fL "$release_url/release-manifest.json" -o release-manifest.json
manifest_sum="$(awk '$2 == "release-manifest.json" {print $1}' SHA256SUMS)"
manifest_actual="$(shasum -a 256 release-manifest.json | awk '{print $1}')"
test -n "$manifest_sum" && test "$manifest_actual" = "$manifest_sum"
expected="$(python3 - "$asset" "$version" <<'PY'
import json
import sys
filename, version = sys.argv[1:]
with open("release-manifest.json", encoding="utf-8") as stream:
    manifest = json.load(stream)
if manifest.get("version") != version or manifest.get("tag") != f"v{version}":
    raise SystemExit("release manifest identity mismatch")
record = next((item for item in manifest["artifacts"]
               if item["archive"]["filename"] == filename
               and item["target"] == "aarch64-apple-darwin"), None)
if record is None:
    raise SystemExit("Apple Silicon macOS artifact missing from manifest")
print(record["archive"]["sha256"])
PY
)"
listed="$(awk -v name="$asset" '$2 == name {print $1}' SHA256SUMS)"
actual="$(shasum -a 256 "$asset" | awk '{print $1}')"
test -n "$expected" && test "$expected" = "$listed" && test "$actual" = "$listed"
mkdir -p "$HOME/.local/bin"
tar -xzf "$asset" ai-cockpit
install -m 0755 ai-cockpit "$HOME/.local/bin/ai-cockpit"
"$HOME/.local/bin/ai-cockpit" --version
~~~

若终端找不到可执行文件，请将 `$HOME/.local/bin` 加入 PATH。

当前 Release 工作流发布全量平台。离线单平台预览将 `publishTarget` 绑定到类型化计划，并从已验证的全量包生成 schema v3 清单。它在新目录只写入所选归档、SPDX SBOM、清单和 `SHA256SUMS`，不包含 Homebrew 公式，也不授权发布或修改既有 tag。工作流中的 `target` 仍只选择升级验收目标。

### Linux GNU 安装（ARM64 与 x86_64）

Linux 制品适用于 GNU libc（glibc）系统，不适用于 musl。以下命令按机器架构选择 v2.0.0 制品，在安装到 $HOME/.local/bin 前，将 SHA-256 与 release-manifest.json 和 SHA256SUMS 核对。需要 curl、Python 3、sha256sum、tar 和 install。

~~~bash
set -eu
version=2.0.0
tag="v$version"
release_url="https://github.com/OWNER/REPOSITORY/releases/download/$tag"
case "$(uname -m)" in
  aarch64|arm64)
    target=aarch64-unknown-linux-gnu
    ;;
  x86_64|amd64)
    target=x86_64-unknown-linux-gnu
    ;;
  *)
    echo "Unsupported Linux architecture: $(uname -m)" >&2
    exit 1
    ;;
esac
asset="ai-cockpit-$tag-$target.tar.gz"
tmpdir="$(mktemp -d)"
trap 'rm -rf "$tmpdir"' EXIT
cd "$tmpdir"
curl -fL "$release_url/$asset" -o "$asset"
curl -fL "$release_url/SHA256SUMS" -o SHA256SUMS
curl -fL "$release_url/release-manifest.json" -o release-manifest.json
manifest_sum="$(awk '$2 == "release-manifest.json" {print $1}' SHA256SUMS)"
manifest_actual="$(sha256sum release-manifest.json | awk '{print $1}')"
test -n "$manifest_sum" && test "$manifest_actual" = "$manifest_sum"
expected="$(python3 - "$asset" "$target" "$version" <<'PY'
import json
import sys
filename, target, version = sys.argv[1:]
with open("release-manifest.json", encoding="utf-8") as stream:
    manifest = json.load(stream)
if manifest.get("version") != version or manifest.get("tag") != f"v{version}":
    raise SystemExit("release manifest identity mismatch")
record = next((item for item in manifest["artifacts"]
               if item["archive"]["filename"] == filename
               and item["target"] == target), None)
if record is None:
    raise SystemExit("Linux artifact missing from manifest")
print(record["archive"]["sha256"])
PY
)"
listed="$(awk -v name="$asset" '$2 == name {print $1}' SHA256SUMS)"
actual="$(sha256sum "$asset" | awk '{print $1}')"
test -n "$expected" && test "$expected" = "$listed" && test "$actual" = "$listed"
mkdir -p "$HOME/.local/bin"
tar -xzf "$asset" ai-cockpit
install -m 0755 ai-cockpit "$HOME/.local/bin/ai-cockpit"
"$HOME/.local/bin/ai-cockpit" --version
~~~

如需在新终端使用该命令，请将 $HOME/.local/bin 加入 shell 启动配置的 PATH。

### Windows x86_64 安装

以下 PowerShell 命令会核对 archive 的已发布 SHA-256，将 ai-cockpit.exe 安装到用户 bin 目录，并把该目录加入用户 PATH。

~~~powershell
$ErrorActionPreference = "Stop"
$version = "2.0.0"
$tag = "v$version"
$releaseUrl = "https://github.com/OWNER/REPOSITORY/releases/download/$tag"
$target = "x86_64-pc-windows-msvc"
$archive = "ai-cockpit-$tag-$target.zip"
$tmpDir = Join-Path $env:TEMP ("ai-cockpit-" + [guid]::NewGuid().ToString())
New-Item -ItemType Directory -Path $tmpDir | Out-Null
try {
  $archivePath = Join-Path $tmpDir $archive
  Invoke-WebRequest -Uri "$releaseUrl/$archive" -OutFile $archivePath
  Invoke-WebRequest -Uri "$releaseUrl/SHA256SUMS" -OutFile (Join-Path $tmpDir "SHA256SUMS")
  Invoke-WebRequest -Uri "$releaseUrl/release-manifest.json" -OutFile (Join-Path $tmpDir "release-manifest.json")
  $manifest = Get-Content (Join-Path $tmpDir "release-manifest.json") -Raw | ConvertFrom-Json
  if ($manifest.version -ne $version -or $manifest.tag -ne $tag) { throw "Release manifest identity mismatch" }
  $record = $manifest.artifacts | Where-Object { $_.target -eq $target -and $_.archive.filename -eq $archive }
  if ($null -eq $record) { throw "Windows artifact missing from manifest" }
  $expected = $record.archive.sha256.ToLowerInvariant()
  $sums = Get-Content (Join-Path $tmpDir "SHA256SUMS")
  $archiveLine = $sums | Where-Object { ($_ -split '\s+', 2)[1] -eq $archive }
  $manifestLine = $sums | Where-Object { ($_ -split '\s+', 2)[1] -eq "release-manifest.json" }
  if ($null -eq $archiveLine -or $null -eq $manifestLine) { throw "Release checksums missing expected entries" }
  $sumDigest = ($archiveLine -split '\s+', 2)[0].ToLowerInvariant()
  $manifestDigest = ($manifestLine -split '\s+', 2)[0].ToLowerInvariant()
  $manifestActual = (Get-FileHash (Join-Path $tmpDir "release-manifest.json") -Algorithm SHA256).Hash.ToLowerInvariant()
  $actual = (Get-FileHash -LiteralPath $archivePath -Algorithm SHA256).Hash.ToLowerInvariant()
  if ($manifestActual -ne $manifestDigest -or $expected -ne $sumDigest -or $actual -ne $sumDigest) {
    throw "Release manifest or archive SHA-256 mismatch"
  }
  Expand-Archive -LiteralPath $archivePath -DestinationPath $tmpDir
  $destination = Join-Path $env:USERPROFILE "bin"
  New-Item -ItemType Directory -Force -Path $destination | Out-Null
  $binaryPath = Join-Path $destination "ai-cockpit.exe"
  Copy-Item -LiteralPath (Join-Path $tmpDir "ai-cockpit.exe") -Destination $binaryPath
  $userPath = [Environment]::GetEnvironmentVariable("Path", "User")
  if (($userPath -split ';') -notcontains $destination) {
    $separator = if ([string]::IsNullOrEmpty($userPath)) { "" } else { ";" }
    [Environment]::SetEnvironmentVariable("Path", ($userPath + $separator + $destination), "User")
  }
  & $binaryPath --version
}
finally {
  Remove-Item -LiteralPath $tmpDir -Recurse -Force
}
~~~

schemaVersion 1 清单不含 Intel macOS 归档。schemaVersion 2 候选还必须包含 `x86_64-apple-darwin` 归档 `ai-cockpit-<tag>-x86_64-apple-darwin.tar.gz` 和对应的 SPDX SBOM。在 Intel Mac 上，从已验证且清单明确列出该目标的发布安装，并同时用清单和 `SHA256SUMS` 校验归档。两种清单均不支持 Linux musl 或 Windows ARM64。

安装后请参阅[开始使用](../getting-started/README.zh-CN.md)。安装不会 attach repository 或批准工作。AI Cockpit 记录范围、验证证据和人类决定，不替代代码审查、provider 权限、生产隔离或组织安全控制。

## 维护者流程

### Outcome 展示

面向人的 `work-item outcome` 命令现在默认输出确定性的四段式摘要：结果、关键变化、剩余不确定性、人的下一步。
完整审计交接仍可使用 `--view full`（MCP 使用 `view: "full"`）。这是仅展示层的变化：机器 JSON、验证、授权、退出码和持久化证据均不变。
本发布说明不声称已经完成用户研究，也不声称带来风险拦截收益。

### 并行验证

独立验证节点和 CI 作业只有在输入身份不可变、没有生产者与消费者依赖、输出隔离且资源受限时才可并行。工作项生命周期和共享状态写入保持串行。

提供方报告 `immutable: false` 时，须核对标签、其指向的提交、清单、校验和、制品摘要和验收回执。失败的标签必须保留。

### CI 质量门与 Runtime shadow 边界

CI 以版本化 `repository_gate_manifest.json` 作为规范 gate 集。类型化 receipt 根据
changed paths、Contract risk 与 workflow stage 选择累加的 `light`、`standard` 或
`strict`。未知、release-owned、高风险、merge 与 release 输入都 fail closed 到
`strict`。runner 校验 Git revisions、Contract 与 manifest digest，再只执行 receipt 中
有序的 gate ID；不能用任意命令替代。

release source quality 始终请求 `strict`。manifest 管理的 Cargo gates 使用逐 package
确定性测试，CI 与 release 都上传 route 和 gate receipts。`.gitattributes` 从 source
archive 排除 `.ai` 与生成目录，同时保留 Cargo 源码和 lockfile。

`cockpit-runtime-shadow-policy --execute` 的回执标明同一次路线作业已验证的 Runtime 及
`verify --command git --args version` 的冒烟结果，不证明所选仓库 profile、Work Item
证据或影响图已完成验证。PR 阶段，归档 Work Item 的文档提升和状态一致性检查需要合并后同步
的记录，因此标为 `not_applicable`（`deferred_until_synchronized_main`）；其余选定门禁仍执行。

Rust 源码包不复制参考项目的 `Makefile.ai`。发布使用 `.gitattributes` 保留的 Cargo
源码和锁文件构建。

### 发布候选版本

#### 类型化 ReleasePlan 边界

每次发布 dispatch 先由可信工作流检出中的 `ai-cockpit __resolve-release-plan`
解析为一个带版本、绑定身份的 `ReleasePlan`。
该 envelope 包含模式、源码与治理身份、允许的阶段、阶段转移和
`planDigest`；后续 job 只消费它投影出的模式，不再从原始 dispatch 布尔值重新推断路由。
支持的模式为 `normal_release`、
`post_release_acceptance`、`close_only` 和 `independent_public_acceptance`。

发布入口不接受依赖旧仓库历史的请求；发布后验收和仅收尾恢复在同一份 plan
中绑定既有 workflow run 身份。不存在按版本编写的临时发布例外。若以后需要新恢复路径，
先为类型化 plan 增加经审查的模式或 schema migration，不能用临时输入绕过 plan。

发布和发布后恢复还要求选定 Work Item 在构建或公共验收开始前具有完整的
`resourceContext`。廉价 preflight 会生成一份 `release-lifecycle-handoff.json`，其中绑定
`planDigest`、Work Item/Contract，以及候选 Runtime 的确切版本和 digest。close barrier
会消费这份记录；记录缺失或与 plan 不一致时以 `governance_binding_failed` 失败，且不会改写失败或历史证据。

审查合并 Work Item 且同步默认分支后，通过显式 workflow dispatch 启动发布。先创建并推送
annotated Git tag 作为不可变输入，再在 dispatch 中携带治理 Work Item identity。不要使用
`gh release create`，因为它可能在 workflow 验证候选版本之前创建 provider Release 和 lightweight tag。
只有当前仓库的首次全平台发行可省略 `from_tag`，且工作流必须确认没有已发布前版。安装、授权与制品验收不省略。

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

tag push 本身不会启动发布。dispatch-only workflow 会拒绝缺失或 lightweight tag、缺失 Work Item
identity、已存在但未通过身份校验的 provider Release，或 peeled commit 不是已审查 source commit 的 tag。
发布失败后 tag 永久保留；下一个候选版本必须递增一个 patch 版本。

只发布 Intel macOS 时，把 `publish_candidate=true` 换成
`publish_intel_candidate=true`。工作流要求尚无 Release 的 annotated tag，以及带有 Intel
归档的最近一个正式公开前版。发布前验证原生 Intel 安装和 N−1，关闭前核验公开安装和升级回执。
发布资产仅含 Intel 归档、SPDX SBOM、清单和校验文件。全局 latest 与通用 Homebrew tap
保持原样。仅做候选验收时使用 `stage_intel_candidate=true`。

#### 打 tag 之前的候选预检

tag 会冻结发布源码：workflow 读取 tag 的 peeled commit，失败的 tag 永久保留。因此在执行 `git tag -a` **之前**，先对候选
提交运行严格发布路由中的轻量层：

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

### 开始前

你需要一个已发布且绑定身份的 Release、目标 repository 路径，以及与操作系统匹配的 archive。Homebrew
安装需要已安装 Homebrew；macOS/Linux 手动校验使用 `shasum` 和 `awk`，Windows 使用 PowerShell。
`gh attestation verify` 是可选的额外 provenance 校验。

### macOS 主安装方式

在维护的 Homebrew tap 可用后，从已发布的 release line 安装 Formula：

将发布方提供的 tap 显式设置为 TAP。

```bash
brew install "$TAP/ai-cockpit"
ai-cockpit --version
brew test "$TAP/ai-cockpit"
```

升级和卸载：

```bash
brew update
brew upgrade "$TAP/ai-cockpit"
brew uninstall ai-cockpit
brew untap "$TAP"                 # 可选
```

从 schemaVersion 1 清单生成的 Formula 支持 Apple Silicon。schemaVersion 2 的 Formula 会按 Mac 的架构选择 Apple Silicon 或 Intel 归档及对应的校验值。Formula 仅适用于 macOS。验证对应的公开发布资产后，方可使用 Intel Formula。

### 验证 Release 制品

从同一个已发布 GitHub Release 下载 archive、`release-manifest.json` 和 `SHA256SUMS`。
发布校验和覆盖多个制品，请取与所下载压缩包对应的条目进行校验。

```bash
archive="ai-cockpit-v2.0.0-aarch64-apple-darwin.tar.gz"
expected="$(awk -v name="$archive" '$2 == name {print $1}' SHA256SUMS)"
actual="$(shasum -a 256 "$archive" | awk '{print $1}')"
test -n "$expected" && test "$expected" = "$actual"
gh attestation verify "$archive" --repo OWNER/REPOSITORY
```

如果 Release 已存在，也可以使用 GitHub CLI 下载准确的三个文件：

```bash
archive="ai-cockpit-v2.0.0-aarch64-apple-darwin.tar.gz"
gh release download v2.0.0 --repo OWNER/REPOSITORY \
  --pattern "$archive" --pattern release-manifest.json --pattern SHA256SUMS
```

文件名、target、checksum、manifest 和 attestation subject 必须一致。单独的上传或
semantic tag 不能证明安装完整。
CLI 和 MCP 的 `verify` JSON 会输出 `runtimeVersion` 与 `runtimeDigest` 这两个 Runtime identity fact。
发布后 acceptance harness（不是 Core 自身）必须在接受 Release evidence 前，将它们绑定到公开下载的 binary；
在 harness 之外使用这些 JSON 时，比较责任属于调用者。

#### 后续 candidate 的制品绑定 SBOM 策略

SHA256SUMS 涵盖各压缩包及其目标平台 SBOM。每份按目标命名的 SPDX 2.3
文档保留 dependency scan，并增加一个 release-archive Package 与一个 release-binary File。
`DOCUMENT DESCRIBES` 该 Package，Package `CONTAINS` 该 File；两个节点都携带从实际 staged
archive 与其中 executable member 计算的非零 SHA-256。错误的 target、version、文件名、digest、
节点数量或关系会在 candidate 聚合前失败。source dependency scan 或 SBOM 文件名本身绝不等于
adopter acceptance。

公开资产包括每个发布目标的 archive 和 target SBOM，以及 `release-manifest.json`、`ai-cockpit.rb` 和 `SHA256SUMS`。manifest 绑定各目标制品。`SHA256SUMS` 按文件名稳定排序，每个目标制品、manifest 和 Formula 各记录一次。最终 provenance 覆盖全部公开文件，包括 `SHA256SUMS`。
额外的 build-named SBOM、其他 orphan publishable 文件、重复或
缺失的 checksum entry、digest 不匹配都会 fail closed。现有 staged/public adopter acceptance
与 attestation gates 仍位于该验证之后。

### 发布后 adopter 验收

发布前，`staged_adopter_acceptance` 把下载的 candidate archive、manifest 与 checksums
绑定到 source `HEAD`，执行规范 adopter lifecycle、isolation checks 与 cleanup proof。
独立的 `staged_adopter_upgrade_acceptance` 使用上一公开 Release 升级到该 staged target。
publish 依赖这两个 job。其 receipt 记录 `stagedCandidate: true` 和
`releasePublished: false`，不会改写 provider Release truth。

持久化 adopter acceptance 基线：`aarch64-apple-darwin`。每个公开版本均须以持久化在仓库中的公开二进制验收回执建立该基线。

验收当次发布时，托管 Linux（`x86_64-unknown-linux-gnu`）和 Apple Silicon（`aarch64-apple-darwin`）各自需要与该目标对应的验收回执。

```bash
"$COCKPIT_RELEASE_BIN" adopter-acceptance \
  --repository OWNER/REPOSITORY \
  --tag v2.0.0 \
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
  --to-tag v2.0.0 \
  --target aarch64-apple-darwin \
  --output ./release-adopter-upgrade-acceptance
```

它证明旧 adopter 检测、审查门控迁移、历史字节保持、继续运行以及隔离的
repository/runtime identity。这是发布后 evidence，不能用源码构建替代，也不能改写
Release truth。迁移验收 artifact 与 adopter 安装路径分开维护。

所选 Runtime 必须支持迁移 harness 所需的回执字段。

发布前 staged N-1 job 使用公开 N-1 archive 与 staged candidate archive，不使用源码构建
或任意 verification command。发布后，release workflow 会在 publication handoff 之后用独立的
`adopter_upgrade_acceptance` job 执行这个 harness。对于显式 publication dispatch，workflow 通过 provider
API 解析紧邻的上一个已发布 semantic Release。第一个公开 Release 会写入带 checksum 的
`adopterAcceptance: not_applicable` receipt。维护者也可以手动触发 workflow，提供
`from_tag`、`to_tag` 和可选的 `target`；手动触发只消费已经发布的 artifact，永远不会发布
Release。即使验收失败，job 也会上传 `acceptance.json`、各步骤 JSON/stderr、两个 Runtime
identity 记录和 `SHA256SUMS`。

### 手动 archive 安装

macOS/Linux 用户下载对应的 `.tar.gz` 和 `SHA256SUMS`，选择准确的 Rust target，校验 archive，
再将 `ai-cockpit` 放入 `$HOME/.local/bin`：

```bash
target="aarch64-apple-darwin" # 选择与机器匹配的 target
archive="ai-cockpit-v2.0.0-${target}.tar.gz"
expected="$(awk -v name="$archive" '$2 == name {print $1}' SHA256SUMS)"
actual="$(shasum -a 256 "$archive" | awk '{print $1}')"
test -n "$expected" && test "$expected" = "$actual"
mkdir -p "$HOME/.local/bin"
tar -xzf "$archive"
install -m 0755 ai-cockpit "$HOME/.local/bin/ai-cockpit"
case ":$PATH:" in
  *:"$HOME/.local/bin":*) ;;
  *) echo "请先将 $HOME/.local/bin 加入 PATH" >&2; exit 1 ;;
esac
"$HOME/.local/bin/ai-cockpit" --version
```

Windows 用户下载 `.zip` 和 `SHA256SUMS`，比较准确 checksum，解压到用户 bin 目录，并将该目录加入用户 `PATH`：

```powershell
$archive = "ai-cockpit-v2.0.0-x86_64-pc-windows-msvc.zip"
$expected = Get-Content .\SHA256SUMS |
  Where-Object { ($_ -split '\s+')[1] -eq $archive } |
  ForEach-Object { ($_ -split '\s+')[0].ToLowerInvariant() }
$actual = (Get-FileHash .\$archive -Algorithm SHA256).Hash.ToLowerInvariant()
if ([string]::IsNullOrWhiteSpace($expected) -or $actual -ne $expected) { throw "Archive checksum mismatch" }
$destination = Join-Path $env:USERPROFILE "bin"
New-Item -ItemType Directory -Force -Path $destination | Out-Null
Expand-Archive .\$archive $destination -Force
$userPath = [Environment]::GetEnvironmentVariable("Path", "User")
$userPath = if ([string]::IsNullOrEmpty($userPath)) { "" } else { $userPath }
if (($userPath -split ';') -notcontains $destination) {
  [Environment]::SetEnvironmentVariable("Path", ($userPath.TrimEnd(';') + ";" + $destination), "User")
}
$env:Path = "$destination;$env:Path"
& "$destination\ai-cockpit.exe" --version
```

### Rust 开发者 fallback

核实已发布标签的身份后，可以使用此方法。
发布完成后，workspace 含多个 package，必须显式选择 `cockpit-cli`：

```bash
cargo install --git https://github.com/OWNER/REPOSITORY.git --tag v2.0.0 --locked --root "$HOME/.local" --bin ai-cockpit cockpit-cli
"$HOME/.local/bin/ai-cockpit" --version
cargo uninstall --root "$HOME/.local" cockpit-cli
```

### 回滚

回滚时下载指定的历史 Release archive，验证其 manifest 与 digest 后再手动替换 binary。无版本号的
Homebrew Formula 始终跟踪当前 release，不是回滚选择器。

发布流程明确分离两种身份：不可变 tag 及其 peeled source commit 标识产物，
workflow dispatch commit 标识编排代码。流程在昂贵操作前将本地 tag 与远端
peeled tag 校验一致，并记录两种身份；不能要求二者相同，也不能改写已有 tag。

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
