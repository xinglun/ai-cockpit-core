---
author: Ray
title: "Core source file budgets"
description: "Find the byte limit for each Core file class and decide when to split the file."
audience: [contributor, maintainer, reviewer]
status: current
authority: canonical
verificationGate: docs_acceptance
---

# Core source file budgets

The Core source gate checks every committed file in the selected source tree.
It uses uncompressed Git blob size in bytes, not the archive size or the local
checkout's line endings. All existing and new files use the same policy.
It does not apply the Core policy to target repositories.

| Class | Hard maximum |
| --- | ---: |
| Production Rust, including first-party build and CI tooling | 160 KiB |
| Rust tests (including test support) | 192 KiB |
| Handwritten Markdown | 32 KiB |
| Agent guidance in AGENTS.md, `.ai/` and `agents/` | 12 KiB |
| The three generated command references | 128 KiB |

Below 80% is green. From 80% through the stated maximum, the gate prints a
yellow warning and the remaining bytes without rejecting the candidate.
Above the maximum, the red result rejects the candidate and reports the
amount over budget. Oversized files must be split by responsibility, not
by arbitrary length. The existing aggregate budget for the default Agent
reading set remains separate.

The native source preflight runs in local, hosted and release routes. It
uses the Git tree already loaded for the source policy, so the size check
does not read individual blobs. Generated command references still pass
their own generation check. Binary fixtures and lockfiles are not classified
as source code or Markdown.

## Repair and review

Treat a red finding as a required structural repair. Identify the
responsibilities mixed in the file and move them behind narrow interfaces in
the existing dependency direction. Do not suppress the rule, move code into a
fixture, or split by line count. The repaired original and all files extracted
from it must be green in the remediation review, not merely yellow.

Re-run the file budgets on the entire candidate, then recheck dependency
direction, public entry points, and relevant regressions. Verify that gates
and formal verification still track moved implementation paths and that
documentation anchors still resolve. Ordinary yellow warnings remain
non-blocking; the green target applies to reviewers accepting a red repair.

Release preflight and release source-quality gates require every governed Core file to be green. A yellow file remains non-blocking in ordinary development, but rejects a release candidate until it is green.
