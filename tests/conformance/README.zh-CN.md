---
author: Ray
title: "Conformance harness"
description: "说明如何运行共通一致性检查并解读验证结果。"
audience: [contributor, reviewer]
status: current
authority: navigation
verificationGate: docs_acceptance
---

# Conformance harness

已提交的离线语义测试使用合成夹具，不会下载或执行外部参考 Runtime。此干净源码副本有意不包含历史上特定来源的清单和参考语料，因此逐文件比较门禁会 fail-closed，直到另行审查并配置获准的非公司语料。本副本不声称历史 V1 兼容或覆盖率。

可运行独立的离线语义夹具：

```bash
cargo test -p cockpit-core --test conformance -- --test-threads=1
```

可选的可执行 oracle 在此副本中未配置，也不是托管 CI 的依赖。
