---
author: Ray
title: Implementation knowledge
description: Deterministic, evidence-bound knowledge records for completed Work Items.
audience:
  - adopter
  - maintainer
  - reviewer
status: current
authority: canonical
verificationGate: docs_acceptance
capabilityClaims:
  - evidence_bound_knowledge
---

# Implementation knowledge

[English](implementation-knowledge.md) · [简体中文](implementation-knowledge.zh-CN.md) · [日本語](implementation-knowledge.ja.md)

Implementation knowledge is a derived projection of validated, archived Work
Items. It is not agent memory, a second fact source, or a design authority.
The Contract, verification evidence, archive, and final Outcome remain the
authoritative records.

## What an adopter can query

```text
ai-cockpit knowledge query --repo /path/to/repository \
  --topic <topic> --component <component> \
  --state archived --work-item-id <id>
```

The `archived` filter matches the projection row state in both index versions. It does not establish verification, closure, deployment, or cleanup.

The Runtime applies the supplied filters conjunctively and returns stable,
repository-bound records. `--v2` requests the richer `KnowledgeV2Record`
projection, including truth state, confidence, evidence references, unknowns,
and the snapshot digest. An explicit query may materialize or rebuild the
repository-local derived index under `.ai/knowledge/`; the response reports
`projection.materialization`, `projection.path`, and
`projection.writeBoundary=repository-local-derived`. This write never
authorizes a new change and never changes Contract, evidence, archive, or
decision authority.

Lifecycle commands do not silently materialize Knowledge. If the derived index
is missing, malformed, stale, or incomplete, the explicit query path rebuilds
and revalidates it from the archived source, or returns a visible
partial/unknown result. The source digest is a cache validator only; archived
records remain the source of truth.

The derived index binds both the archived inputs and the serialized records.
The source digest validates cache freshness, while the records digest detects
changes to the cache with the source digest held fixed. After content
validation, a clean matching Git revision permits reuse without rereading
every archive file. Dirty or unknown source state falls back to content
hashing. Version 2 projects the same archive record with provenance, and
the legacy index remains readable.

## Archived Work Item facts

The ordinary index query supports topic, component and state filters. The CLI
also supports `--v2`. For the archive experience view, use one of these CLI forms:

- Known archive: `ai-cockpit knowledge query --repo <repository> --experience --work-item-id <archived-id>`
- Overlapping scope: `ai-cockpit knowledge query --repo <repository> --experience --context-work-item <active-id>`

For MCP `knowledge_query`, use `{"view":"experience","workItemId":"<archived-id>"}`
or `{"view":"experience","contextWorkItemId":"<active-id>"}`. The context
parameter requires experience mode in both transports. Keep the ordinary
filters out of this view: CLI `--experience` cannot be combined with
`--v2`, `--topic`, `--component` or `--state`; MCP experience does not
accept `topic`, `component` or `state`.

Both scopes honor exclusions. An overlap is a lead, not proof of current
applicability or authorization. This view is read-only and never writes an index.

The query reports HEAD, the verified active Contract digest when scoped, and
the historical verification snapshot separately. It cites the verified archive
and any supported verification receipt. An unproven overlap, missing context,
a scope change during the query, or an input limit produces partial coverage,
not a confirmed no-match. An archive does not prove deployment, closure, or
cleanup. Missing evidence does not become a successful verification.

The initial advisory recommends an optional query with the current Work Item ID
before editing. Startup reads no archive, index, or extra Contract for it.
An explicit query always observes the latest effective Contract. Only a complete
focused lookup with no matches allows one wider query in the same repository.
This advice is not a prerequisite or approval.

A scope change under review is not used by contextual lookup. The query then returns partial coverage without results or a reason to widen the search. After the new effective scope is admitted, the workflow may recommend one new focused query before editing that scope. A replay, equivalent scope, or prose-only change does not create a new recommendation. No query is started automatically.

## Explicit boundary with the reference source

The reference documentation also describes date, merged-commit,
`latestKnownRecord`, and explicit supersession filters. The current Rust
projection intentionally exposes only the repository-bound filters above;
those additional dimensions are not silently inferred and are not part of
this release's CLI/MCP contract. A future addition must have its own Contract,
schema, tests, and tri-language documentation.

Knowledge is not semantic search, vector retrieval, fuzzy recommendation,
RAG, or a promise that a new repository has the same implementation. Empty
results do not prove that a topic was never handled. Dates, supersession, and
benefit claims are shown only when explicitly recorded in evidence.

## Shared Runtime and adopter inheritance

The installed Runtime is shared, but every query carries an explicit `--repo`.
Indexes, records, evidence, and adapter state stay inside that repository's
`.ai/` context. An adopter inherits this read-only evidence boundary, not the
reference repository's generated records or source Python/Make commands.

## Maintainer contracts

### cockpit-repository / knowledge_projection

**`implementation_approach`.** Build and persist a request-scoped, provenance-aware implementation
approach.  This explicit command is the write boundary for the approach
projection; read-only callers should use `implementation_approach_read_only`.

**`implementation_approach_read_only`.** Build the same implementation approach projection without materializing an
`.approach.json` artifact.  `work-item inspect` uses this variant so that
inspection remains a truthful read-only operation.

**`generate_knowledge_v2`.** Return knowledge v2 projections without replacing the legacy index.  The
projection is derived from archive contracts and bound to one snapshot.
