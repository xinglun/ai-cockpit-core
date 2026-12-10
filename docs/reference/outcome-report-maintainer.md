---
author: AI Cockpit maintainers
title: "Outcome maintainer contracts"
description: "Repository assembly and MCP projection contracts for maintaining the human Outcome handoff."
audience:
  - maintainer
  - reviewer
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
---

# Outcome maintainer contracts

[Human-facing Outcome](outcome-report.md#maintainer-contracts)

## Maintainer contracts

### cockpit-mcp / lib

**`parameter_schema`.** Project one protocol-owned parameter fact into MCP JSON Schema.
Keeping this projection here (rather than repeating defaults and enums in
the adapter) lets capability discovery and the MCP tool list change
together when the protocol definition changes.

### cockpit-repository / outcome_render

**`OUTCOME_DELIVERY_MAX_SEGMENT_CHARS`.** Keep each assistant message bounded while retaining the complete body in
the structured delivery object.  Splitting is deterministic and Unicode
safe; it never changes the evidence-derived human text.

**`OutcomeAssemblyMetadata`.** The facts used to assemble a human Outcome are bound to one validated
observation boundary. This metadata is diagnostic evidence only; it never
grants lifecycle or authorization permission.

**`FinalizationProjection`.** The renderer and machine protocol intentionally share one finalization
projection model. It is an observation for recovery guidance and never
decides whether an operation is permitted.

**`OutcomeRenderInput`.** Fully assembled, already validated facts consumed by the human renderer.

Repository reads and governance validation happen in the assembly helpers;
`render_human_outcome` only formats this value and does not need a root
directory or filesystem access.

**`delivery_continuity`.** Separately versioned, read-only continuity facts for a validated
predecessor/successor chain. These are rendered for the human handoff
and are not inserted into the canonical Task Outcome report.

**`legacy_outcome`.** The legacy lifecycle projection, when present, read inside the same
guarded observation as `outcome`.  CLI/MCP may expose this additive
compatibility shape without performing an unguarded second read.

**`DeliveryContinuityProjection`.** A handoff view over local archive state and external delivery obligations.
It is deliberately separate from `OutcomeDelivery.delivery_state`, which
only describes the assistant-message transport boundary.

**`MaterialReviewReferenceProjection`.** Read-only context from an authenticated predecessor material-review
receipt. It reports source-blob overlap only; it is not scanner output,
review authority, or a substitute for the current request.

**`outcome_render_input_from_outcome`.** Assemble render-only repository facts around an already obtained Outcome.
This is useful for callers that have a validated projection from another
observation boundary while keeping the renderer itself filesystem-free.

**`assembly_observation_ledger`.** Capture every repository-local dependency which can influence the Outcome
handoff before any assembly reads occur. The candidate sets are separate
from fixed files so additions and removals cannot be hidden by a digest of
only the files that happened to exist at the first read.

**`register_delivery_continuity_observations`.** Add the exact predecessor-chain records and receipt references consumed by
the continuity projection to the same observation boundary as the current
Outcome. No predecessor material request is reconstructed here.

**`resource_observation_facts`.** Finalization verification reads local branch/worktree state in addition to
repository records. Include those observations in the assembly boundary so
a cleanup race cannot be rendered from a stitched record-only view.

**`OutcomeRenderView`.** Select the human-facing Outcome projection without changing the underlying
OutcomeV2 or TaskOutcomeReport data.

**`render_human_outcome`.** Render the repository Outcome as an explicit, human-facing handoff.

This is intentionally shared by the CLI and MCP adapters. The OutcomeV2
value is produced and validated by outcome_v2; this function only projects
it for a conversation. Contract text remains in its original language and
no governance decision is inferred or translated.

**`render_human_outcome_with_timezone`.** Add a requested IANA lifecycle view to the human handoff. Audit query owns
the timestamp source and timezone conversion; this function never changes
the persisted UTC facts or the ordinary Outcome representation.

**`prepare_archive_outcome_delivery`.** Prepare the immutable, full-view payload used by archive delivery.  The
archive manifest digest is part of the identity, so a later archive or
evidence change cannot be silently delivered as the old result.

**`archived_outcome_v2_value`.** Archived Outcome files retain additive legacy lifecycle fields alongside
the OutcomeV2 projection. Select the versioned projection explicitly so
a legacy transport field neither alters nor prevents immutable delivery.

**`archive_outcome_render_input`.** Build the archive-delivery view from the manifest-bound Outcome bytes.

Archive delivery is a historical handoff. It deliberately does not reread
current close decisions, provider state, or verification evidence: those
facts may have changed after archive and would otherwise create a mixed
observation that no longer describes the delivered snapshot.

**`replaced_predecessor_manifest_digest`.** A native replacement retirement preserves unfinished records. It is not a
successful finish/archive and must never enter that verifier's compatibility
route. The caller has already validated the successor recovery lineage;
join its exact predecessor identity to the separate native retirement format.
