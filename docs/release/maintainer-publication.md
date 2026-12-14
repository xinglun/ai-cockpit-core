---
author: Ray
title: "Maintainer release procedures"
description: "How maintainers verify, preview, publish and verify a release."
audience:
  - maintainer
status: current
authority: canonical
verificationGate: docs_acceptance
capabilityClaims:
  - release_distribution
---

# Maintainer release procedures

[日本語](maintainer-publication.ja.md) · [简体中文](maintainer-publication.zh-CN.md)

## Maintainer procedures

### Work and release branches

Merge a work branch into `main` after its CI passes, then clean up that
branch. Cut a separate Release branch from the updated baseline. Run fresh
full Release verification there and fix any release-specific failures on that
branch. After verifying the public version and downloads, merge Release fixes
back into `main` and clean up the Release branch. Keep the PR, tag, and release
records.

### Outcome presentation

For the short summary and full audit view, see [Read a Work Item Outcome](../reference/outcome-report.md).

### Parallel verification

Independent validation nodes and CI jobs may run
concurrently only when they share an immutable input identity, have no
producer-consumer dependency, and use isolated outputs with bounded resource
use. Work Item lifecycle changes and shared-state mutations remain serialized;
the ordinary single-Work-Item serial path remains supported. Parallel
eligibility does not promise a fixed wall-clock speedup.

If the provider reports `immutable: false`, verify the tag, peeled commit, manifest, checksums, archive digests and acceptance receipt together. Failed tags remain reserved.

### CI quality and Runtime shadow boundary

The registered gate manifest is authoritative. Development CI runs only the checks affected by the actual candidate diff, with a conservative fallback if impact is uncertain. Release runs its complete required plan anew and does not reuse CI results. Both routes bind their receipts to the tested source and ordered gate IDs. See [CI and Release evidence](../reference/ci-release-evidence.md). `.gitattributes` excludes `.ai` and generated roots from the
source archive while retaining Cargo sources and lockfile.

The `cockpit-runtime-shadow-policy --execute` receipt identifies the pinned
route build Runtime and its `verify --command git --args version` smoke result.
It does not attest that the selected repository profile, Work Item evidence,
or affected graph has been verified. On pull requests, the closed Work Item
documentation promotion and status-consistency checks are recorded as
`not_applicable` (`deferred_until_synchronized_main`); they require synchronized
post-merge records. The other selected gates still run.

The Rust source distribution does not carry the reference project's
`Makefile.ai`. The release builds from Cargo sources and the lockfile retained
by `.gitattributes`.

### Publishing a candidate

#### Typed ReleasePlan boundary

Every dispatch is resolved by the trusted workflow's Rust resolver into a typed `ReleasePlan`. It binds the source and applicable governance evidence, allowed stages and `planDigest`; a later job cannot promote a preview into publication or close.

| Dispatch route | Evidence and boundary |
| --- | --- |
| Work Item-governed full release (`normal_release`) | Use `publish_candidate=true` with `work_item_id` or `contract_path`. The selected Work Item must provide the required `resourceContext`, Contract, and lifecycle handoff; the release plan binds their evidence. It builds and accepts all five platforms before publication. |
| Clean-source preview (`source_only_preview`) | Set `source_only_preview=true`, `to_tag`, `source_only_pull_request`, and `source_only_ci_run`; leave publishing off. The workflow checks the exact merged PR and its successful standard CI, then builds and packages all five native targets with SBOMs and tests each archive on its native runner. No new tag is needed; it does not aggregate a public bundle, publish, or close a Work Item. |
| Clean-source full release (`source_only_release`) | Use `publish_candidate=true`, the same exact merged PR and CI run, and an already-bound annotated `to_tag`; leave preview off. No Work Item, Contract, or close action is supplied. Full publication still requires candidate acceptance and public verification. |
| Scoped macOS | `stage_intel_candidate=true` or `stage_apple_silicon_candidate=true` stages one target without publishing or closing. With applicable Work Item evidence, `publish_intel_candidate=true` is the only hosted single-target publication route. Do not combine these flags. |
| Public verification and recovery | `post_release_acceptance` binds the prior publication handoff without rebuilding or republishing. `close_only` uses prior successful receipts. `independent_public_acceptance` checks a published pair and does not publish or close a Work Item. |

#### Source-only publication

Rule ID: `release.clean-source`

Use this route for the exact reviewed source, without a release Work Item. If you cannot verify the source or do not have release authority, stop before creating a tag. The Work Item commands below are a different route.

The clean-source routes require an authorized initiator and provider-bound evidence for the exact tested source. Do not combine them with Work Item, Contract, recovery, reuse, or scoped-target inputs. Use the preceding stable public Release for `from_tag`; omit it only for a verified first full release and its preview. An old-history publication route is not offered by this workflow; historical evidence compatibility does not authorize publishing a tag.

1. **Check the source before tagging.** Gather the exact source commit, merged PR, successful standard CI run and planned tag. The read-only preflight reports the version, targets, tag conflicts and typed plan. It does not build, tag, publish or grant authority.
2. **Preview without a tag.** Use the clean-source preview row above. Check the five packages and their `ai-cockpit-preview-native-install-*` receipts. Each receipt binds the source, archive, SBOM and executable, and confirms install from the archive plus `attach` and `status` in a fresh Git repository. This does not verify a public download or Homebrew tap, and the formal Release reruns its full checks without reusing preview results.
3. **Tag and release only after preview passes.** An authorized maintainer or administrator creates the immutable annotated tag and dispatches the full clean-source release from the default branch. The resolver rechecks the tag, requester role, CI and source. Strict quality, five native targets, SBOMs, checksums, installation and public acceptance still apply.

#### Work Item-governed dispatch

The commands below are for the **Work Item-governed full release**. After review and merge, synchronize the default branch and bind its exact candidate commit to a new annotated tag. Push that tag, then dispatch the workflow. Do not use `gh release create`, which can create a Release or a lightweight tag before validation.

```bash
: "${TO_TAG:?set the reviewed candidate tag}"
: "${WORK_ITEM_ID:?set the reviewed Work Item ID}"
git fetch origin main --tags
git tag -a "$TO_TAG" -m "ai-cockpit $TO_TAG"
test "$(git cat-file -t "$TO_TAG")" = tag
test "$(git rev-parse "${TO_TAG}^{}")" = "$(git rev-parse HEAD)"
git push origin "$TO_TAG"
gh workflow run release.yml --repo OWNER/REPOSITORY --ref main \
  -f from_tag="${FROM_TAG:-}" \
  -f to_tag="$TO_TAG" \
  -f publish_candidate=true \
  -f work_item_id="$WORK_ITEM_ID"
```

The tag push alone does not publish. For publication, the workflow rejects missing, lightweight, or mismatched tags. The Work Item route requires the appropriate governance binding; the clean-source route uses the exact merged PR and CI evidence instead. Do not move or reuse a failed tag.

An Intel-only public Release requires an annotated tag with no existing Release and the nearest stable public predecessor with an Intel archive. It verifies native Intel installation and N−1 before creation, then checks public install and upgrade receipts before close. The Release contains only the Intel archive, its SPDX SBOM, the manifest and checksums. It leaves the global latest Release and the common Homebrew tap untouched. The offline one-target bundle preview is separate; it does not grant publication.

#### Candidate preflight before the tag

The commands in this section are for a Work Item-governed candidate. For clean source, use the workflow preview described above.

The tag freezes the release source: the workflow reads the tag's peeled commit and a failed tag is reserved
permanently, so run candidate preflight **before** `git tag -a`:

```bash
cargo run --locked -p cockpit-cli --bin ai-cockpit -- __candidate-preflight --repo . --candidate <finish commit> \
  --work-item <WI> --to-tag vX.Y.Z --gate-plan-bin <Runtime> [--archive <archive commit>]
```

For an explicit runtime-shadow override on a route that selects the shadow gate, add
`--runtime-shadow-policy-bin /absolute/path/to/cockpit-runtime-shadow-policy` and
`--runtime-shadow-policy-sha256 <trusted build SHA-256>` to the same Rust command.
Use the binary and digest from the same trusted build. This local invocation does
not establish hosted artifact provenance.

Candidate preflight waits for repository prechecks to pass. When dependencies and available CPUs allow, the independent prechecks and workflow regressions run in sequence on a separate lane alongside other candidate checks. Commands, dependency failures, timeouts, and report ordering are unchanged.

`__candidate-preflight` also refuses a candidate whose workspace software version (and `Cargo.lock` workspace packages) differs from the target tag, so a verdict for `vX.Y.Z` always describes a candidate that carries `X.Y.Z`.

The tool never creates, moves or deletes a tag and never writes to the repository. It reports the tag state
(`absent`, `bound` to the candidate, or `reserved` at another commit or as a lightweight tag), runs the cheap gates
exactly as the manifest defines them, lists the heavy gates it did not run (they still run in `source_quality` and
are not claimed), and checks the finish-to-archive transition when an archive commit is given. It also evaluates the Contract-aware gate (declared scope, review and route) that `source_quality` runs first: a changed path outside the declared scope blocks the whole release. Scope can only be corrected with `work-item amend`, which needs an explicit human review after the checkpoint and is impossible after archive, so declare the Work Item's own documentation projection in scope at start and run the preflight right after committing the content, before verification. A change to the
candidate makes its verification evidence stale. Repair it while the Work Item is still active: reopen it with a
`retry` recovery decision (valid only in `checkpointed` or `finish_ready`, before archive), verify again, finish
again, and rerun the preflight. After archive and tag push the source is frozen; a tag that does not peel to the
repaired candidate stays reserved and the next candidate advances one patch version. A tag without a provider
Release is an unpublished reserved candidate, not an installation baseline.

#### Artifact-bound SBOM policy for later candidates

SHA256SUMS covers each archive and its target-specific SBOM.
Each target-named SPDX 2.3 document retains the dependency scan and adds one
release-archive Package plus one release-binary File. `DOCUMENT DESCRIBES` the
Package, the Package `CONTAINS` the File, and both nodes carry the nonzero
SHA-256 calculated from the actual staged archive and executable member. A
wrong target, version, filename, digest, node cardinality, or relationship
fails before candidate aggregation. The source dependency scan or an SBOM
filename alone is never adopter acceptance.

The full public inventory contains one archive and one target SBOM per target, plus `release-manifest.json`, `ai-cockpit.rb`, and `SHA256SUMS`. A selected-target inventory excludes the Formula. The manifest binds the available target artifacts, and `SHA256SUMS` lists each artifact, the manifest, and any included Formula exactly once in stable filename order. The final provenance covers the published inventory, including `SHA256SUMS`.
An extra build-named SBOM, other orphan publishable file, duplicate checksum
entry, missing entry, or digest mismatch fails closed. Existing staged/public
adopter acceptance and attestation gates remain downstream of this validation.

### Homebrew acceptance for macOS

The target command is `brew install xinglun/tap/ai-cockpit`. Keep the reader placeholder until the exact command has been verified against the public release. The release owner must make that exact command work on a clean supported Homebrew setup with no project tap already added. Test the approved public release on Apple Silicon and Intel. Verify that Homebrew resolves the intended formula and that the installed executable reports the approved version. Keep the exact public artifact, platform and installation receipt. A generated formula, uploaded asset, local install, or command that works only with a prior project tap is not a pass. If either target cannot pass, do not mark the macOS installation route accepted.

This check is after publication. External catalog acceptance is not a dependency of source CI or initial release asset creation.

### Post-release adopter acceptance

Before publication, `staged_adopter_acceptance` binds the downloaded candidate
archive, manifest, and checksums to source `HEAD`, runs the canonical adopter
lifecycle and isolation checks, and proves cleanup. On the same native Linux
runner, a separate execution shard upgrades from the previous public Release
to that staged target. Both roles must complete before publication. Their receipts say
`stagedCandidate: true` and `releasePublished: false`; they do not rewrite
provider Release truth.

Persisted adopter acceptance baseline: `aarch64-apple-darwin`. Establish this baseline for each published version using its repository-persisted public-binary acceptance receipt.

For the release under review, hosted Linux (`x86_64-unknown-linux-gnu`) and Apple Silicon (`aarch64-apple-darwin`) each require their own target-specific acceptance receipt.

```bash
"$COCKPIT_RELEASE_BIN" adopter-acceptance \
  --repository OWNER/REPOSITORY \
  --tag 'v<version>' \
  --target aarch64-apple-darwin \
  --output ./release-adopter-acceptance
```

The harness downloads only the named public Release, pins the extracted binary
by SHA-256, creates an isolated Cargo adopter, runs attach/profile/Agent doctor,
preserves `first-adopter-smoke` as `not_ready`, proves Work Item lifecycle and
evidence reuse, and emits `acceptance.json` plus `SHA256SUMS`. It never uses a
workspace or local Runtime binary. A failed post-release acceptance records
`releasePublished: true` and `adopterAcceptance: failed`; it does not rewrite
the already-published Release. Coverage for a second technology stack is a
separate future Work Item.

The lifecycle close in this post-release receipt is a complete structured Human
Decision. The harness requires the actor, authority source, reason, evidence
reference, policy reference, decision time, and resume condition. It copies the
regular, non-symlinked `.ai/decisions/<work-item>.close.json` into the
acceptance artifact and emits a binding record containing the adopter
`repositoryId`, Work Item ID, decision digest, and validation result. A missing,
foreign, incomplete, or mismatched close receipt fails closed; it cannot turn a
published Release back into an unpublished one.

Before either the old or new Work Item is closed, the harness exercises the
Runtime's resource-finalization boundary: `finalize-plan` binds the fixture's
branch/worktree context before verification. After archive, the harness
commits the archive on the fixture branch, fast-forwards the surviving control
worktree, removes the exact fixture branch and worktree, and only then records
`finalize` plus `finalize-verify` with `disposition: deleted`. This is a real
lifecycle requirement, not a cosmetic step; a retained resource must make
`close` fail closed.

After the receipt outputs are finalized, every success, failure, or interruption
path removes only its validated temporary `run_root`. `cleanup.json` and the
`cleanupState`/`cleanupError` fields in `acceptance.json` record the cleanup
result. A cleanup failure is fail-closed: the process exits non-zero and the
receipt becomes `adopterAcceptance: failed`, while `releasePublished` remains
true. Target and platform remain explicit, including the Linux x86_64 baseline
when that target is selected.

The N-1 harness returns zero only when both upgrade acceptance and cleanup pass;
an unset exit status is never treated as success.

The isolation receipt includes typed before/after manifests for files,
directories, symlinks, metadata, and digests. HOME and XDG_CONFIG_HOME are
forbidden-write roots. TMPDIR and CARGO_HOME are explicitly classified as
allowed Runtime-write roots; their writes are recorded rather than mistaken
for global configuration writes. Both public and N-1 harnesses resolve the
host `RUSTUP_HOME` and active toolchain before entering isolation, pass
`RUSTUP_TOOLCHAIN` explicitly, and refuse an implicit toolchain download.

To prevent a release from leaving configuration or documentation behind, the
manifest-backed strict repository gate runs the Rust `cockpit-cli` version
consistency precheck. It validates all three language routes and current archive
examples. After publication, the Rust `cockpit-release` check validates the
public Release manifest and asset names. Historical N-1 references remain
explicit and are not mistaken for the current baseline.

The CI and release workflows pin every action to a full commit SHA. Their
Node-based actions use the official stable Node24-compatible baseline, and
`cockpit-action-runtime-policy` checks both workflows for stale,
unpinned, or missing action refs. A future action-runtime change must update
that policy and this release note together.

#### N-1 schema migration acceptance

Set `PREVIOUS_RELEASE_TAG` to the verified predecessor from the current release plan. Use that previous public Release and the version under test. For an unchanged schema the harness records `migrationState: not_required` after verifying compatibility.

Run the prebuilt helper on Linux or macOS. The native Windows command is `cockpit-release.exe adopter-upgrade-acceptance` with target `x86_64-pc-windows-msvc` and local drive paths. It uses tagged Win32 cleanup identities. A legacy Git Bash cleanup receipt must be resumed with the Git Bash upgrade harness from the version that created the receipt.

```bash
cockpit-release adopter-upgrade-acceptance \
  --repository OWNER/REPOSITORY \
  --from-tag "${PREVIOUS_RELEASE_TAG:?set the verified predecessor tag}" \
  --to-tag 'v<version>' \
  --target aarch64-apple-darwin \
  --output ./release-adopter-upgrade-acceptance
```

This proves old-adopter detection, review-gated migration, byte-preserved
history, continued operation, and isolated repository/runtime identity. It is
post-release evidence and must never be replaced by a source build or used to
rewrite Release truth. The migration acceptance artifact is maintained
separately from the adopter installation path.

Use a Runtime that supports the receipt fields required by the migration harness.

Before publication, the staged N-1 role uses a public N-1 archive and staged
candidate archive without a source build or arbitrary verification command.
After the publication handoff, `adopter_acceptance` runs public installation
and upgrade on one Linux runner. The two roles run independently and retain
separate evidence. Independent public acceptance runs only the upgrade role.
For full publication, `from_tag` must match the immediately preceding stable
public Release found through the provider API (excluding drafts and prereleases).
Only a verified first public Release may omit it and record
`adopterAcceptance: not_applicable`. Independent public acceptance of an older
pair uses already-published artifacts only and does not count as formal N−1,
publish, or close. The job uploads
`acceptance.json`, per-step JSON/stderr, both Runtime identity records, and
`SHA256SUMS` even when acceptance fails.

Release publication has two deliberately separate identities: the immutable tag
and its peeled source commit identify the artifact, while the workflow dispatch
commit identifies the orchestration code. The workflow validates the local tag
against the remote peeled tag before expensive work and records both identities;
it must never require them to be the same or rewrite an existing tag.

CLI and MCP `verify` JSON expose `runtimeVersion` and `runtimeDigest` as Runtime
identity facts. The post-release acceptance harness—not the Core by itself—must
bind those fields to the downloaded public binary before accepting release
evidence; a caller using the JSON outside that harness owns the comparison.

[Verify published Linux and Windows packages](maintainer-package-verification.md)
