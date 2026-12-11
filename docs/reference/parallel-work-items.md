# Govern parallel Work Items

Attached linked worktrees of the same Git repository share one slot capacity and compare the active holder’s exact recorded scope. Release from the original worktree with the matching lease ID. Old checkout-local leases are not migrated or deleted; silently ignoring them would allow duplicate admission. If a holder or original lease cannot be verified, preserve the record and restore the original worktree/evidence before retrying. Independent Git repositories still use independent slots.

Before using these slots after an upgrade, stop older Runtime processes for the same repository. Earlier versions do not participate in the shared lock and can still pass the compatibility check when the repository schema is unchanged. An otherwise complete inventory is not proof of a safe mixed-version quota. Unknown historical occupations are never reclaimed automatically.

Parallel execution is Contract-bound. A boundary JSON contains the additive
`concurrencyBoundary` object with `implementationPaths`,
`generatedEvidencePaths`, `verificationOutputPaths`,
`serializedProjectionPaths`, a human reason, schema version, and `maxWorkers`.
Bind it explicitly:

```bash
ai-cockpit work-item boundary --repo /path/to/repository --id WI-990003-example \
  --file boundary.json
ai-cockpit work-item declare --repo /path/to/repository --id WI-990003-example \
  --parallelizable
ai-cockpit work-item slot acquire --repo /path/to/repository --id WI-990003-example
ai-cockpit work-item slot list --repo /path/to/repository
ai-cockpit work-item slot release --repo /path/to/repository --id WI-990003-example \
  --lease-id <lease-id>
```

The existing intelligence sidecar remains the source for dependencies,
declared conflicts, and the compatibility projection. When a Contract
boundary is present, both Work Items must have explicit compatible declarations
and all four path classes are compared conservatively. Missing, malformed,
unsupported, absolute, parent, or ambiguous paths serialize execution and
cannot authorize a slot. `maxWorkers` controls these repository-local slots;
it is not `verify --workers`, which only bounds one verification run. Leases
are exclusive files under the Git common directory’s AI Cockpit slot store, carry repository and Work
Item identity, and have no implicit expiry. MCP exposes the same bounded
surface as `work_item_parallel` with explicit `inspect`, `acquire`, `release`,
and `list` actions. If a slot record is quarantined, CLI and MCP `inspect`
still show verified records and mark `parallelSlotInventory.status` as
`quarantined`. An incomplete inventory is not admission or archive evidence.
Preserve the unreadable record and restore verified original lease evidence
before retrying those operations.

Acquisition compares the candidate with actual slot holders; a waiting
declaration alone does not block unrelated work. A dependency is complete only
when its exact archive and approved Close are verified. That evidence does
not transfer the dependency's authority. Pause an affected Work Item and
release its exact lease before changing its Scope. Use the same Work Item's
formal Contract amendment for a governed boundary, then recheck and acquire
a slot again.

A protected Work Item needs its own currently valid, explicitly approved
`reserve_parallel_slot` action and the exact request caller. Taking a slot is
only a reservation, not permission to write source or reuse another Work
Item's grant. Withdrawal blocks new reservations without removing the
existing lease; release it by its exact ID. Slot acquisition or declaration
never repairs a pending publication; inspect the same Work Item and resume
the original verification recording or finish flow under current authority.
