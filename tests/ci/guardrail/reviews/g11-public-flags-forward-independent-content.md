---
author: Ray
title: Independent review of G11 public flag and alias formatting
description: Record independent content review and the exact local regression.
audience: [maintainer, reviewer]
status: current
authority: navigation
verificationGate: docs_acceptance
---

# Independent review of G11 public flag and alias formatting

Ray maintains this summary. The reviewer, OpenAI Codex — independent AI content review (/root), 2026-12-29T22:45:48+09:00, is independent of the
implementer and accepts the exact candidate `e84e31bb26855783aabad171d91a85b9a42c2565`, tree
`4d1d81d624a57c8e1cc293924aba1bfec7571c53`. The accepted plan revision is `0f9a301e0a0afede0d5c7d1d0b258867669a3105`.

- `crates/cockpit-cli/src/public_help.rs` — `100644 14a401f567a1a76b7e5142ded3454e7b5dfd2cf8`

The one-file diff shares primary flag and visible alias formatting while preserving public inventory and JSON help visibility policies independently. Positional fallback, primary and alias ordering, hidden inputs, parser behavior and original checks remain intact. The exact unit fixture verified the public inventory row across three languages and the JSON flags and alias list.

The exact macOS x86_64 test passed once and exited zero. The raw log gives
the duration, independent target and build paths, and source SHA, tree and
clean status before and after. Log: `codex-independent-public-flags-e84e31b-20261229-222445.log`.
SHA-256: `40bcef31741248b48b82e26bbf70cc602879685293c2e5df3d00120b35dfcea4`.

Original hosted Gates, formal proofs, complete docs_acceptance, and release
were not run in this review.
