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

### 变更与证明的评审证据

不需要任何外部服务、仓库变量或密钥。护栏（`cockpit-guardrail`）把被测提交与
`tests/ci/guardrail/` 记录的最近一次受入基准进行比较。每个改动的源文件都必须被某项变更决定
点名：该决定要在改动之前由未参与实装的评审方受入并提交，改动之后再受入实际提交的内容。迁移
台账同样受审，既有决定只能追加，提交历史中出现第二个基准链起点会被拒绝（改写历史检测不到）。“改动之前”依据提交祖先关系
判定，作者可以重排。改动的纯规则需要已登记的 Verus 证明，已证明的文件只要存在就必须保持有证明，
删除规则需要后继规则的证明或明确声明撤回；纯规则只按文件名（`rule.rs`、`*_rule.rs`）或已有证明编译它来识别。新增或修改的仓库
Gate 必须通过准入规则，其声明的输入只核对到“清单中确有可能观测它的执行项”。发布时还会拒绝
任何尚未迁移的 Gate。报告绑定提交、tree、Gate 清单、形式规格与固定的工具链，正式作业记录报告
摘要。

用 `cockpit-guardrail plan-digest <decision.json>` 确认受审计划。摘要覆盖决定中除验收本身以外的内容。先行评审固定标识、基线、
需求、路径、义务种类、Gate 标识、退役项与范围修正，证据与 Gate 摘要可后补。根目录和 docs 下的 Markdown
及护栏记录（基线、决定和评审）若编入程序或被源码符号链接指向，也按源码处理。台账始终
按源码处理。只有没有新增源文件时，`RuleWithdrawn` 才免除后继证明。

每个后继基线必须指明前驱并通过对照前驱的核验。迁移台账必须恰好登记每个冻结 Gate 一次，并拒绝未知标识。
新增 Gate 的命令选择和义务标识必须各自唯一。准入要求独立验收，且物理事实或可信结构尚无见证覆盖。已准入的 Gate 未变时保留资格。冻结 Gate
经审查修正范围时仅变更 `impactInputs`，只能移除已无匹配的模式。替代受入后须退役原冻结 Gate，不得撤回受入。
退役时，物理事实或可信结构检查由新准入的 Gate 或覆盖原命令选择范围的 Gate 承接。
逻辑和调用路由由证明或类型边界承接。

Verus 执行每个已登记的正例阶段和全部反例配置；只有预期的断言出现在精确的源码位置时，才接受
反例。

这里的独立性是流程规则。记录、判定器以及运行它的 CI 步骤都来自候选提交，因此作者可以自写
受入记录或削弱检查，报告标明 `process_only`。这些检查不认证任何人，也不能证明 Git、
filesystem、process 或 OS 的物理事实。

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
