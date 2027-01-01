---
author: Ray
title: "Native safety invariants"
description: "Check native process ownership and filesystem assumptions before changing platform code."
audience: [contributor, maintainer, reviewer]
status: current
authority: canonical
verificationGate: docs_acceptance
---

# Native safety invariants

Review these invariants when changing native process and filesystem calls.

## Process ownership

- The bounded Git runner in `cockpit-git/src/bounded_process.rs` sets Linux child subreaper
  state only in the dedicated supervisor. The supervisor reaps its own
  children and signals only the worker process group it created and still owns.
- The verification runner in `cockpit-verification/src/lib.rs` retains the
  child handle while inspecting process identity. Linux `waitid` uses an
  initialized output buffer and the exact unreaped child ID. macOS
  `proc_pidinfo` in `cockpit-verification/src/execution/native_process.rs`
  receives the size of the writable output structure. A
  process-group signal uses the freshly spawned group's ID.
- The composition runner in
  `cockpit-verification/src/composition/process_observation.rs` uses
  process probes that deliver no signal. It treats permission or inspection
  errors as potentially live processes. On Windows it closes the process
  handle after inspection.
- The repository collaboration adapter in
  `cockpit-repository/src/collaboration/composition_supervision.rs` duplicates standard handles into
  owned files. It checks for pipes before changing shared status flags and
  directs child-exit queries at the exact unreaped child.

## File descriptors and OS buffers

- Verification opens path components relative to held parent directory
  descriptors. NUL-terminated names and `O_NOFOLLOW` preserve the component
  and symlink checks. Successful opens transfer each fresh descriptor to an
  owner exactly once.
- Composition keeps the inotify or kqueue descriptor live through each wait.
  It watches the held directory descriptor, initializes event structures, and
  bounds each write to the supplied buffer.
- The evidence store borrows a live file or directory handle for metadata
  lookup. The caller retains ownership and the output buffer is writable.
- Release the receipt index lock explicitly on scope exit. On Unix, a child
  forked by another thread before exec may still hold a duplicate descriptor.
  If unlocking fails, the lock lasts until the last descriptor closes.
- The Windows resource lifecycle adapter passes NUL-terminated input during
  path conversion and advertises the exact capacity of the writable output.
