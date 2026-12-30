---
author: OpenAI Codex
title: Independent Agent guidance assertion content review
description: Reviews preservation of first-start and canonical document checks under two ordinary Cargo targets.
audience: [maintainer, reviewer]
status: current
authority: navigation
verificationGate: docs_acceptance
---

# Independent Agent guidance assertion content review

OpenAI Codex (independent AI content review), 2026-12-31T06:28:19+09:00, accepts the two test blobs at `c3f20df73510092dcb03be828d01179db08f2096` on prior independent plan `9ec3a146dccad487cbf88c403d81209e5215cd9c`. Canonical content digest `38453ccbe39d0408c56dc75ef1134fe07033fa84077f45e1ee5f8eeef928f731`.

All 41 original assertions are unchanged within their respective groups. The existing install test retains the 20 first-start output assertions. The new guidance target retains the other 21 and the six original compiled document inputs, including the exact normalization and matching rules. The original install target name and its 14 test names are unchanged, confirmed by independent listing at the plan tree and comparison with the fixed candidate listing. Both targets are present in the fixed package listing. Nothing changes the registered selectors or production sources.

The original fixed macOS candidate logs record 14/14 install and 1/1 guidance tests, zero ignored and filtered, with format, diff, strict target Clippy, SSOT and dependency checks passing. The original candidate checker had only these two pending records. The first baseline listing failed under the default 1.93.0 invocation (original log retained). The retry pinned to the installed 1.100.1 toolchain succeeded and ran no tests. Whole-workspace, other-platform, hosted, document-acceptance and release witnesses were not run.
