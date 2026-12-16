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
directory to keep a warm cache. Pass only a trusted shell wrapper outside the
repository. It receives the generated target as its first argument; use Bash's
normal exit status to preserve the preflight result.

```sh
cache-closeout run -- "$trusted_wrapper" "$source" "$sha" "$base" "$receipt_dir"
cache-closeout summary
cache-closeout reuse "$managed_id" -- "$trusted_wrapper" "$source" "$sha" "$base" "$receipt_dir"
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
