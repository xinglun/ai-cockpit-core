---
author: Ray
title: "CI 与发布证据"
description: "明确所有权的 provider 派生 CI 与公开 Release 证据。"
audience:
  - adopter
  - maintainer
status: current
authority: canonical
verificationGate: docs_acceptance
keywords: [ai-cockpit, ci, release, evidence]
---

# CI 与发布证据

CI 和 Release 记录属于委托证据。它们的权威来自托管 provider 和准确的公开制品，而不
来自 PR 正文、Agent 消息或本地“已通过”声明。Rust Runtime 可以绑定并校验这些记录，
但不会冒充 GitHub Actions 或企业审批系统。

## CI 证据

版本化的 `tests/ci/repository_gate_manifest.json` 与 CI 路由绑定仓库、Contract、base
revision、head revision、有序 gate ID 以及路由/清单摘要。最终 gate 报告
记录每个必需 gate 及其结果。托管 adapter 还应保留 provider workflow run、job 名称、job
结论和准确的 head SHA。

必需 job 是明确集合。跳过或失败的 job 仍必须出现在记录中，不能为了让聚合看起来绿色
而省略。聚合结论必须与每个 job 结果和失败原因一致。PR 正文或人的描述不能替代 provider
run，本地 fixture 也不能提升为托管 assurance。

开发 CI 根据实际验证的 Git 差异及其影响范围选择检查。影响无法确定时，保守扩大
验证范围，不把未验证当成通过。Release 独立重跑全部已登记的检查，不复用开发 CI 的
结果。独立干净源码 Release 中，已验收的 main CI 仅证明源码起点。Linux x86_64/ARM64、macOS Intel/ARM64、Windows x86_64 各自原生执行全部适用门禁；平台限定用例需适用兄弟平台的执行证据，准确的五路台账须在同一源码树、计划 digest 和 run attempt 下汇总。失败或缺失不得作为例外。在发布分支修复并重新执行全量 Release；汇总和交付验收完成后才创建不可变标签。选测不授予权限，仓库绑定的判断仍由 Rust Contract gate 负责。

### Pull Request 生命周期路径

CI selector 记录 `selectionMethod`，quality 在开始验证前核对它与 event stage 和 Contract path 的一致性。active PR Contract 使用 candidate Runtime verification、Rust Contract gate，以及绑定同一 verification receipt 的 repository package coverage。archived PR Contract 对 checkout 的源码执行现有只读 Rust Contract gate，然后对当前 head 执行 repository gates 和 package coverage，不启动新的 Work Item verification，也不复用其历史 receipt。普通 PR 与 main push 在没有 Contract receipt 时仍保留必需的 repository/package checks。未知 method 或 event/Contract path 不一致会在 package execution 前失败；archive 或缺失 receipt 都不允许跳过 Contract gate。

先前 active head 的成功 run 不能转化为后来 archived head 的证据。保留两次 provider run、准确的 head identity 及失败记录，按当前必需的 job 和 receipt 判断 merge readiness。

### 形式化验证的评审证据

维护者的 proof-review 工具将每个 Verus object 绑定到精确的 proof root、共享规则、已登记的生产代码输入及 driver phase。driver 核对所有预期的正例 symbol，并分别执行每个已登记的反例配置；只有预期的断言诊断出现在精确的源码位置时，才接受反例。specification helper 记录为定义，不计为已证明的定理。

初次源码评审或待验收的评审不是已验收的证明。只有当前 input binding 不变、proof kind 一致，且独立固定的台账 digest 绑定了实际存在的内容寻址 solver receipt 和 review receipt，才能复用已独立验收的 object。solver receipt 绑定原始输出和精确 phase，独立评审绑定同一 object、input 和 solver receipt。只有 digest 格式不算证据。过期、缺失、未解决或 unknown 的 object 不得作为已验收结果复用。这些检查不认证外部审批者，也不能证明 Git、filesystem、process 或 OS 的物理事实；这些事实仍需要原生观测和各自的证据。

## Release 证据

发布 workflow 绑定 version、tag、源 commit、Cargo.lock 摘要、目标归档、可执行文件成员、
校验和清单、SBOM 和 provenance。每个目标都必须拥有预期归档布局，并从实际发布字节重新
计算校验和。SBOM 和 attestation subject 必须指向同一源和制品身份。单独的 tag 或上传文件
不是稳定的公开 Release。

Release 证据有明确状态：

| 状态 | 含义 | 授权边界 |
| --- | --- | --- |
| `candidate` | 发布前的 staged 源/制品记录。 | 可支持 review，但不证明公开 Release。 |
| `verified` | 对准确源 commit 且必需 job/制品通过的 provider 证据。 | 可支持发布步骤，仍不是已发布 Release。 |
| `published` | 绑定准确公开 Release 和完整制品集合的 verified 证据。 | 公开发布事实，不是企业认证。 |
| `failed` | provider 或制品检查失败并记录原因。 | 不能授权 `verified` 或 `published`。 |

发布后的 adopter harness 另产生 acceptance receipt，绑定下载的不可变 tag/制品、二进制和
归档摘要、隔离仓库身份、生命周期证据以及清理/隔离 manifest。成功的 adopter receipt 证明
该 binary 治理过那个 adopter；不证明覆盖所有技术栈或所有企业环境。

## 所有权与失败

本地 Runtime 和 manifest 检查是 repository evidence。托管 run/job 结果、合并观察、签名、
SBOM 发布、attestation、分支保护和企业审批仍由外部或 provider 负责。AI Cockpit 在收到
时记录它们的身份、来源、assurance、采集时间、摘要、有效性和原始引用，但不会伪造 provider
结果。

缺失 job、从聚合中隐藏跳过/失败 job、head/base 不一致、制品或 SBOM 摘要错误、校验和重复
或缺失、JSON 损坏，或没有 provider-bound evidence 的发布状态都会 fail closed。保留失败
receipt 和源身份；不要把已经发布的 Release 改写成未发布，也不要把失败 receipt 用于后续
版本。

对象工程 adopter 也遵循同一边界：共享 Runtime 在工程外，仓库状态隔离在 `.ai/`，每次
调用都使用显式 `--repo <path>`。
