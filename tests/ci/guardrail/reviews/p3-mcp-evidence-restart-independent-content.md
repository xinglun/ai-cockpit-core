---
author: OpenAI Codex
title: Independent content review for read-only MCP evidence retrieval
description: One exact test verifies independent local reads of a synthetic evidence file.
audience: [maintainer, reviewer]
status: current
authority: navigation
verificationGate: docs_acceptance
---

# Independent content review for read-only MCP evidence retrieval

OpenAI Codex (independent AI content review), 2026-12-30T10:28:01+09:00 accepts the sole test object `100644 a2731298d64003ef37102a084298e6d5634bca83` at `crates/cockpit-cli/tests/mcp_evidence_restart.rs`, candidate `37a101858bea7b4f5943924862e25feabb31c854`, tree `3d95dd531b7d13d95df60acfea692a32d53938dd`, with accepted prior plan `8b8f34f475dafeb1a034551f6170b95db8d18ba9`.

The test starts two bounded sequential local stdio sessions with the same pinned binary. Each performs initialization and one evidence read of a fictional unknown-result file. The second uses the ordinary identifier rather than the relative path. The assertions compare the independently prepared canonical reference, file-byte digest and JSON, check clean exits and exact responses, and verify unchanged bytes and directory inventory. No real approval or authorization records are in the fixture. The existing query, compatibility and protection checks are unchanged.

Independent macOS x86_64 validation on Rust 1.100.1 selected only `fresh_mcp_processes_read_the_same_unknown_evidence_by_path_and_id`. One test passed, exit 0, in 3.66 seconds. Both MCP sessions exited successfully with the same runtime identity. Before and after, the independent checkout was clean at the same candidate and tree. Raw evidence is `codex-independent-p3-mcp-evidence-restart-37a1018-pinned/resume.log` with SHA-256 `942b819a7a24b86718e14a04bb090f7abb37f4287ea0bf906a3ca2557790b4d0`. Exact stdout SHA-256 is `ab3bce807515f765798c8a49dd7b1f12ad153fd2c4cd4861c779deedecbf5ffc`. Exact stderr SHA-256 is `539e8134ee24186a1b3b03602dc4f01e6c4934a6ebff5eb5cdd6ae8f2edcf7ba`.

The initial Rust 1.93.0 failure remains in `codex-independent-p3-mcp-evidence-restart-37a1018/compile.stderr` with SHA-256 `37d41e19b1d17842a808144e4916e32515fd4c2bb454f4a3a6006faf81a953f4`. The pinned toolchain built the target successfully. Its first wrapper stopped before launching the test because it expected the artifact under the target directory. The exact run reused the Cargo-reported artifact under the isolated build directory and recorded each child exit.

The acceptance is scoped to the test file and local fresh-process retrieval. Production reopening, durable identity, approval, settlement, recovery, hosted checks and release remain unverified.
