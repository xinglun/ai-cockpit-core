---
author: Ray
title: "Managed local preflight cache"
description: "Preserve reusable macOS preflight build outputs and safely retire unused managed caches."
audience: [contributor, maintainer, reviewer]
status: current
authority: canonical
verificationGate: docs_acceptance
---

# Managed local preflight cache (macOS)

This opt-in local tool has no hosted-CI or Release execution path. Other systems
reject real operations explicitly. Build once with Rust into a private,
owner-controlled directory **outside the candidate checkout**. Retain that
directory to keep a warm cache. Pass a trusted native Rust executable outside all
Git checkouts. The executable must be a thin macOS Mach-O matching this tool's
architecture. Scripts are rejected before launch; no interpreter fallback is
used. The executable receives the generated target as its first argument and
in `CARGO_TARGET_DIR`. Its exit code becomes the preflight exit code; a signal
leaves the managed cache indeterminate.

```sh
cache-closeout run -- "$trusted_native" "$source" "$sha" "$base" "$receipt_dir"
cache-closeout summary
cache-closeout reuse "$managed_id" -- "$trusted_native" "$source" "$sha" "$base" "$receipt_dir"
```

The first launch creates a private managed target and prints its ID. Never adopt
an existing target or give the target to an unmanaged process. Hold on uncertain
child or consumer state. A returned wrapper exit is not proof that cleanup is
safe, or evidence that preflight passed.

Only after verifying independently that no process may still use the cache,
explicitly retire the ID with `retire ID --cleanup-confirmed`.
Then wait at least 24 hours. `summary` and `check ID` only preview. `apply ID`
is the explicit, time-bounded deletion of that ID. Hold unfamiliar paths,
symbolic links, foreign mounts, and old unmanaged caches. Source, Git records,
logs, receipts, and workspace files are outside the managed root. If deletion
times out, treat it as incomplete; no successful cleanup is reported.

The formal lease check verifies the same transition and age rules used by the
tool. It does not verify how macOS reports child exits, who holds a lock, target
identity, filesystem ownership, clock observations, or when deletion finishes.
Those observations stay in the native checks; a retired, old-enough lease is
only a candidate for inspection, never deletion authority on its own.
