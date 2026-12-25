---
author: Ray
title: "Lightweight verification and soft gates"
description: "Proportional, evidence-bound verification without weakening mandatory governance controls."
audience: [adopter, maintainer, reviewer]
status: current
authority: canonical
verificationGate: docs_acceptance
---

# Lightweight verification and soft gates

[简体中文](lightweight-verification-and-soft-gates.zh-CN.md) · [日本語](lightweight-verification-and-soft-gates.ja.md)

Development CI can omit checks only after the candidate's impact has been determined. A skipped check is not a pass. If the verified diff cannot establish what is affected, CI selects a conservative fallback. See [CI and Release evidence](ci-release-evidence.md).

An advisory result gives the reader a warning and a suggested action. It cannot stand in for a mandatory check or authorize work. A failed required check still needs a fix or the explicitly authorized decision for that boundary. Release runs all its required checks anew, even if development CI already passed.

For a target repository, use its own Work Item, Contract, and repository context. A result in another repository is not evidence for this one. See [Verification semantics](verification-semantics.md) for how to read results.
