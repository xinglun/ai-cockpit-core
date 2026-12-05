---
author: AI Cockpit maintainers
title: "最终替代验收"
description: "证明 Rust Runtime 替代参考 Runtime 的可重复验收边界。"
audience:
  - adopter
  - maintainer
  - reviewer
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
capabilityClaims:
  - final_replacement_acceptance
---

在源码仓库中构建验收工具（不构建受测 Runtime），然后明确指定源码仓库和受测仓库：

```sh
cargo build --locked --offline -p cockpit-verification --bin cockpit-final-replacement-acceptance
target/debug/cockpit-final-replacement-acceptance --source . --repo <repository>
```

验收目录默认是源码仓库下的 `target/final-replacement-acceptance`。需要明确指定已安装的
Runtime 时，使用 `--runtime <binary>`。该目录记录已安装 Runtime 版本和 binary digest、绑定的 repository identity、
各 gate 结果、`acceptance.json` 和 `SHA256SUMS`。

gate 覆盖离线语义 conformance、adversarial 负向语料、性能回归、release workflow policy、
面向人的 Outcome、合成 local-source policy 测试，以及未复制 Runtime 实现的 tracked-path 检查。

此干净源码副本未配置外部来源语料或比较 oracle，因此不声称历史来源兼容。绿色 receipt
仅证明本验收边界，不授权合并或发布。
