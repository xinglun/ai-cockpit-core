---
author: AI Cockpit maintainers
title: "Release Distribution Architecture"
description: "How a verified Rust build becomes an installable AI Cockpit runtime without confusing installation with attachment."
audience:
  - adopter
  - maintainer
  - reviewer
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
capabilityClaims:
  - release_distribution
keywords: [ai-cockpit, release, homebrew, distribution, provenance]
---

# Release Distribution Architecture

Cargo.toml defines the package version. It becomes an installation baseline after publication and acceptance of the matching artifacts. An unsuccessful tag stays reserved. Upgrade acceptance uses the immediately preceding published version.

## Purpose

This page answers: **what is trusted during release, how can a person install
the runtime, and where does Homebrew stop?**

Publication starts only from a reviewed, synchronized default branch through
an explicit workflow dispatch. The annotated tag is pushed first as an
immutable input, and the dispatch carries the explicit Work Item identity.
The provider Release is created by the workflow after all source, artifact, and
staged-acceptance gates pass; maintainers must not pre-create it with
`gh release create`. A missing or lightweight tag, an omitted Work Item
identity, or a tag whose peeled commit is not the reviewed source commit is
rejected, and a failed semantic tag is permanently reserved. A tag push alone
does not start publication.

## Audience

Read it before installing AI Cockpit or reviewing the release pipeline. It is
written for adopters first, with the identity checks called out for maintainers.

## Outcome

You will know which artifact is the source of truth, how the five target builds
are bound together, what the tap handoff may do, and why installation never
silently attaches a repository.

## Release and installation flow

```text
source commit + immutable tag
            │
            ▼
source quality + policy gates
            │
            ▼
five target builds (archive + SBOM)
            │
            ▼
canonical manifest + SHA256SUMS
            │
            ▼
artifact smoke tests + provenance attestation
            │
            ▼
        GitHub Release
       ┌────┼───────────────┬─────────────────┐
       ▼    ▼               ▼                 ▼
 Homebrew  verified       Cargo Git        manual archive
 Formula   archive        fallback          install
       │    │               │                 │
       └────┴───────────────┴─────────────────┘
                         ▼
                   `ai-cockpit`
                         │ explicit attach
                         ▼
       target repository + `.ai/cockpit.toml` + `.ai/project.json`

homebrew-handoff.json ──► external tap review (when a maintained tap exists)
                          (outside this repository's Runtime authority)
```

The release manifest binds version, tag, commit, target, runner image, archive,
SBOM, bytes, digests, and provenance subject. `SHA256SUMS` covers exactly the
archive and SBOM files named by the manifest. A provider Release or uploaded
asset alone is not installation evidence.

## What an adopter does

1. Install from the published Homebrew Formula, or download the matching
   archive from the immutable Release.
2. Verify the version, SHA-256 digest, and provider attestation.
3. Run `ai-cockpit attach --repo /path/to/repository` only after reviewing the
   target repository and its Work Item. Attachment is explicit and is the step
   that may create or update `.ai/`.
4. Start the CLI or MCP adapter against the attached repository.

An unattached release-build checkout may remain without `.ai`; this self-governed
checkout intentionally owns its repository-local `.ai/`. `cockpit.toml` remains
TOML under `.ai/`; distribution does not migrate it to JSON.

## Upgrade boundaries

A Runtime-only upgrade replaces the shared executable and leaves every
repository's `.ai/` bytes, Contract, evidence, Work Item, and knowledge state
unchanged. A Repository migration is different: it is an explicit, reviewed,
versioned operation selected by the new Runtime when compatibility reports
`MIGRATION_REQUIRED`. The migration receipt binds the before/after repository
digests and the Runtime version/digest; historical evidence is not rewritten.

The N-1 acceptance harness proves this boundary with old and new public
archives. It is a post-release artifact, never a source-build fallback or a
replacement for Release truth.

Release tags invoke the harness only after publication and its handoff have
completed; the workflow resolves the preceding published Release and uploads
the receipt independently. Manual dispatch requires explicit public
`from_tag` and `to_tag` inputs and never publishes. When no preceding Release
exists, the workflow records a checksummed `not_applicable` result.
Same-schema patch upgrades still execute the harness and record
`migrationState: not_required`; only a schema-changing pair enters the
approval-gated migration branch.

## Trust boundaries

- `cockpit-release` and the release workflow own the local release contract,
  deterministic manifest, Formula projection, hosted checks, and published
  Release identity.
- An external Homebrew tap is a separate provider surface.
- The tap receives a reviewed Formula projection; it does not rebuild binaries.
- Homebrew is a delivery path, not a governance authority. Repository facts and
  human decisions still come from the attached repository and its Work Items.
- Artifact source identity and orchestration execution identity are separate
  bindings. An immutable tag is checked against its remote peeled commit before
  expensive release work; the current dispatch commit is recorded independently
  and cannot rewrite or replace the tag identity.

## Stop conditions

Stop when the tag, workspace version, binary version, commit, manifest, digest,
SBOM, provenance subject, or provider Release identity disagree. Stop when a
handoff is expired, points at another commit, asks for a different destination,
or attempts a direct default-branch mutation. Stop when installation is being
presented as proof that a repository has been attached.

## Next steps

1. [Release and distribution](../release/distribution.md) — adopter commands.
2. [Architecture](../architecture.md) — runtime and evidence ownership.
3. [Reference source parity](../reference/reference-parity.md) — explicit
   differences from the reference template.

## Technical depth

The Rust `cockpit-release` package performs strict manifest, archive, Formula,
and handoff validation. GitHub Actions builds five retained targets, separates
source, verification, attestation, publication, and handoff permissions, and
keeps the external tap mutation outside the default repository token.

## Scanner and receipt boundaries

The release isolation scanner emits one compact JSON record per path, sorted
by UTF-8 path bytes. A missing or non-directory root produces an empty scan.
Symlinks are recorded as literal targets and resolved separately for the
containment check. Targets requiring more than 40 symlink hops are unresolved.
Git selects tracked and unignored paths for source-checkout scans. The Rust
scanner owns the metadata, hashing and JSONL output. When an output directory
is excluded, metadata on its directory ancestors is masked so creating that
output does not masquerade as a source change. The scanner can retain an
out-of-root symlink record for diagnosis even when the separate containment
check rejects the manifest.

Release acceptance is an explicit phase graph. Candidate jobs have no
publication prerequisite, while public acceptance starts from an existing
published identity. Each acceptance path has its own isolation root and
receipt. A retry can reuse an independent path while blocking dependents of
the first incomplete phase. Results outside the selected graph are ignored
and duplicate phases are invalid. Reuse requires completed cleanup and a
matching current identity, phase receipt and evidence digest.

The serialized identity retains the actual isolation paths for audit. The
current digest excludes the physical runner path so a receipt can be restored
elsewhere, while source, artifacts, Runtime, target and isolation-root roles
remain bound. Older receipt stores can carry the pre-relocation digest. After
relocation the evidence basenames are resolved in the restored receipt
directory. The receipt's identity digest must agree with its own identity and
the current operation. Identity paths alone supply no cleanup proof.

The recovery planner is read-only. The executor owns command execution and
the receipt store locks the entire read, modify and write transaction. A stale
lock is reported instead of being removed speculatively. Successful phase
recording is idempotent only for the same evidence digest. Failed,
interrupted and timed-out attempts are appended, and the latest attempt
drives recovery while earlier attempts remain available for audit.

Source-side version and documentation checks use shared typed rules.
Provider checks have a separate entry point. Publication retry reuses an
existing Release only if the immutable tag resolves to the candidate commit
and the provider exposes the exact candidate asset set with matching
digests. Missing digests or extra assets block reuse.

## Maintainer contracts

### cockpit-protocol / release_plan

**`ReleaseRequestInput`.** Raw workflow-dispatch input. Mode selection is resolved in Rust; shell and
workflow code only transport these fields and perform cheap syntax checks.
