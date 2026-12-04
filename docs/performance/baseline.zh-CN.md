---
author: AI Cockpit maintainers
title: "性能测量与基线状态"
description: "如何测量当前 Runtime，并区分本地结果与发布验收证据。"
audience:
  - maintainer
  - reviewer
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
---

# 性能测量与基线状态

这份干净源码没有附带当前候选版本的实测基线，性能目标尚未在此验证。构建或测试通过不等于完成了性能测量。

## 测量当前候选版本

运行本地 status 和仓库观察测试：

```sh
cargo test --locked -p cockpit-cli --test performance -- --nocapture
```

测量端到端进程耗时时，把 `RUNTIME_BIN` 指向待测的确切可执行文件，把 `FIXTURE_REPO` 指向本地基准仓库，
并用 `REPORT_JSON` 指定输出路径，再运行：

```sh
cargo run --locked -p cockpit-verification --bin cockpit-runtime-benchmark -- "$RUNTIME_BIN" "$FIXTURE_REPO" "$REPORT_JSON"
```

测试夹具、冷暖采样、配对比较和单独的开发周期报告见[性能验收](../../tests/performance/README.zh-CN.md)。
保留原始样本，记录候选版本、可执行文件、源码状态、主机、工具链和测量设置。某个阶段无法测量时应如实标记，不记为零。

## 解读结果

预热后的 status 低于 50 ms、缓存命中的增量观察低于 100 ms，这是目标，不是实测结果。首次未命中缓存的观察单独测量。
本地结果仅描述所记录的运行环境，不能替代按发布验收流程对不可变发布候选进行的测量。
