---
author: AI Cockpit maintainers
title: "Release and Distribution"
description: "Release procedure reference; source install only until a real provider release exists in this repository."
audience:
  - adopter
  - maintainer
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
capabilityClaims:
  - release_distribution
keywords: [ai-cockpit, installation, release, homebrew, mcp]
---

# Release and Distribution

> For a source-only checkout, use the source installation instructions in the README. The commands below require published assets from a verified repository. Replace `OWNER/REPOSITORY` with that repository.


## Version-matched installation examples

These examples match source version v2.0.0 and do not declare a published or verified release. Before using a public archive, verify the published manifest and the archive against SHA256SUMS. The manifest lists target, filename, byte count and SHA-256 digest.

The schema-version-2 manifest for v2.0.0 lists five archives:

| Target | Example archive for v2.0.0 |
| --- | --- |
| Apple Silicon macOS | `ai-cockpit-v2.0.0-aarch64-apple-darwin.tar.gz` |
| Intel macOS | `ai-cockpit-v2.0.0-x86_64-apple-darwin.tar.gz` |
| Linux ARM64 (GNU) | `ai-cockpit-v2.0.0-aarch64-unknown-linux-gnu.tar.gz` |
| Linux x86_64 (GNU) | `ai-cockpit-v2.0.0-x86_64-unknown-linux-gnu.tar.gz` |
| Windows x86_64 | `ai-cockpit-v2.0.0-x86_64-pc-windows-msvc.zip` |

Before installation, the Apple Silicon macOS command checks that release-manifest.json is for v2.0.0 and lists the aarch64-apple-darwin archive. It then compares the archive's SHA-256 with both the manifest and SHA256SUMS. It requires curl, Python 3, shasum, awk, tar, and install.

~~~bash
set -eu
version=2.0.0
tag="v$version"
release_url="https://github.com/OWNER/REPOSITORY/releases/download/$tag"
asset="ai-cockpit-$tag-aarch64-apple-darwin.tar.gz"
tmpdir="$(mktemp -d)"
trap 'rm -rf "$tmpdir"' EXIT
cd "$tmpdir"
curl -fL "$release_url/$asset" -o "$asset"
curl -fL "$release_url/SHA256SUMS" -o SHA256SUMS
curl -fL "$release_url/release-manifest.json" -o release-manifest.json
manifest_sum="$(awk '$2 == "release-manifest.json" {print $1}' SHA256SUMS)"
manifest_actual="$(shasum -a 256 release-manifest.json | awk '{print $1}')"
test -n "$manifest_sum" && test "$manifest_actual" = "$manifest_sum"
expected="$(python3 - "$asset" "$version" <<'PY'
import json
import sys
filename, version = sys.argv[1:]
with open("release-manifest.json", encoding="utf-8") as stream:
    manifest = json.load(stream)
if manifest.get("version") != version or manifest.get("tag") != f"v{version}":
    raise SystemExit("release manifest identity mismatch")
record = next((item for item in manifest["artifacts"]
               if item["archive"]["filename"] == filename
               and item["target"] == "aarch64-apple-darwin"), None)
if record is None:
    raise SystemExit("Apple Silicon macOS artifact missing from manifest")
print(record["archive"]["sha256"])
PY
)"
listed="$(awk -v name="$asset" '$2 == name {print $1}' SHA256SUMS)"
actual="$(shasum -a 256 "$asset" | awk '{print $1}')"
test -n "$expected" && test "$expected" = "$listed" && test "$actual" = "$listed"
mkdir -p "$HOME/.local/bin"
tar -xzf "$asset" ai-cockpit
install -m 0755 ai-cockpit "$HOME/.local/bin/ai-cockpit"
"$HOME/.local/bin/ai-cockpit" --version
~~~

If the shell cannot find the executable, add `$HOME/.local/bin` to PATH.

The checked-in Release workflow publishes the full target set. The offline single-platform preview binds `publishTarget` to a typed plan and stages a schema-version-3 inventory from an already validated full bundle. It creates a new directory containing only the selected archive, SPDX SBOM, manifest and `SHA256SUMS`, with no Homebrew formula. It grants no publication or existing-tag update. The workflow’s `target` input still selects the upgrade acceptance target.

### Linux GNU installation (ARM64 and x86_64)

The Linux archives target GNU libc (glibc), not musl. This command selects the v2.0.0 archive for the machine architecture and checks its SHA-256 against release-manifest.json and SHA256SUMS before installing it in $HOME/.local/bin. It requires curl, Python 3, sha256sum, tar, and install.

~~~bash
set -eu
version=2.0.0
tag="v$version"
release_url="https://github.com/OWNER/REPOSITORY/releases/download/$tag"
case "$(uname -m)" in
  aarch64|arm64)
    target=aarch64-unknown-linux-gnu
    ;;
  x86_64|amd64)
    target=x86_64-unknown-linux-gnu
    ;;
  *)
    echo "Unsupported Linux architecture: $(uname -m)" >&2
    exit 1
    ;;
esac
asset="ai-cockpit-$tag-$target.tar.gz"
tmpdir="$(mktemp -d)"
trap 'rm -rf "$tmpdir"' EXIT
cd "$tmpdir"
curl -fL "$release_url/$asset" -o "$asset"
curl -fL "$release_url/SHA256SUMS" -o SHA256SUMS
curl -fL "$release_url/release-manifest.json" -o release-manifest.json
manifest_sum="$(awk '$2 == "release-manifest.json" {print $1}' SHA256SUMS)"
manifest_actual="$(sha256sum release-manifest.json | awk '{print $1}')"
test -n "$manifest_sum" && test "$manifest_actual" = "$manifest_sum"
expected="$(python3 - "$asset" "$target" "$version" <<'PY'
import json
import sys
filename, target, version = sys.argv[1:]
with open("release-manifest.json", encoding="utf-8") as stream:
    manifest = json.load(stream)
if manifest.get("version") != version or manifest.get("tag") != f"v{version}":
    raise SystemExit("release manifest identity mismatch")
record = next((item for item in manifest["artifacts"]
               if item["archive"]["filename"] == filename
               and item["target"] == target), None)
if record is None:
    raise SystemExit("Linux artifact missing from manifest")
print(record["archive"]["sha256"])
PY
)"
listed="$(awk -v name="$asset" '$2 == name {print $1}' SHA256SUMS)"
actual="$(sha256sum "$asset" | awk '{print $1}')"
test -n "$expected" && test "$expected" = "$listed" && test "$actual" = "$listed"
mkdir -p "$HOME/.local/bin"
tar -xzf "$asset" ai-cockpit
install -m 0755 ai-cockpit "$HOME/.local/bin/ai-cockpit"
"$HOME/.local/bin/ai-cockpit" --version
~~~

Add $HOME/.local/bin to your shell startup PATH to use the command in new terminals.

### Windows x86_64 installation

This PowerShell command checks the archive against its published SHA-256, installs ai-cockpit.exe in your user bin directory, and adds that directory to your user PATH.

~~~powershell
$ErrorActionPreference = "Stop"
$version = "2.0.0"
$tag = "v$version"
$releaseUrl = "https://github.com/OWNER/REPOSITORY/releases/download/$tag"
$target = "x86_64-pc-windows-msvc"
$archive = "ai-cockpit-$tag-$target.zip"
$tmpDir = Join-Path $env:TEMP ("ai-cockpit-" + [guid]::NewGuid().ToString())
New-Item -ItemType Directory -Path $tmpDir | Out-Null
try {
  $archivePath = Join-Path $tmpDir $archive
  Invoke-WebRequest -Uri "$releaseUrl/$archive" -OutFile $archivePath
  Invoke-WebRequest -Uri "$releaseUrl/SHA256SUMS" -OutFile (Join-Path $tmpDir "SHA256SUMS")
  Invoke-WebRequest -Uri "$releaseUrl/release-manifest.json" -OutFile (Join-Path $tmpDir "release-manifest.json")
  $manifest = Get-Content (Join-Path $tmpDir "release-manifest.json") -Raw | ConvertFrom-Json
  if ($manifest.version -ne $version -or $manifest.tag -ne $tag) { throw "Release manifest identity mismatch" }
  $record = $manifest.artifacts | Where-Object { $_.target -eq $target -and $_.archive.filename -eq $archive }
  if ($null -eq $record) { throw "Windows artifact missing from manifest" }
  $expected = $record.archive.sha256.ToLowerInvariant()
  $sums = Get-Content (Join-Path $tmpDir "SHA256SUMS")
  $archiveLine = $sums | Where-Object { ($_ -split '\s+', 2)[1] -eq $archive }
  $manifestLine = $sums | Where-Object { ($_ -split '\s+', 2)[1] -eq "release-manifest.json" }
  if ($null -eq $archiveLine -or $null -eq $manifestLine) { throw "Release checksums missing expected entries" }
  $sumDigest = ($archiveLine -split '\s+', 2)[0].ToLowerInvariant()
  $manifestDigest = ($manifestLine -split '\s+', 2)[0].ToLowerInvariant()
  $manifestActual = (Get-FileHash (Join-Path $tmpDir "release-manifest.json") -Algorithm SHA256).Hash.ToLowerInvariant()
  $actual = (Get-FileHash -LiteralPath $archivePath -Algorithm SHA256).Hash.ToLowerInvariant()
  if ($manifestActual -ne $manifestDigest -or $expected -ne $sumDigest -or $actual -ne $sumDigest) {
    throw "Release manifest or archive SHA-256 mismatch"
  }
  Expand-Archive -LiteralPath $archivePath -DestinationPath $tmpDir
  $destination = Join-Path $env:USERPROFILE "bin"
  New-Item -ItemType Directory -Force -Path $destination | Out-Null
  $binaryPath = Join-Path $destination "ai-cockpit.exe"
  Copy-Item -LiteralPath (Join-Path $tmpDir "ai-cockpit.exe") -Destination $binaryPath
  $userPath = [Environment]::GetEnvironmentVariable("Path", "User")
  if (($userPath -split ';') -notcontains $destination) {
    $separator = if ([string]::IsNullOrEmpty($userPath)) { "" } else { ";" }
    [Environment]::SetEnvironmentVariable("Path", ($userPath + $separator + $destination), "User")
  }
  & $binaryPath --version
}
finally {
  Remove-Item -LiteralPath $tmpDir -Recurse -Force
}
~~~

A schema-version-2 candidate must include the Intel macOS archive
`ai-cockpit-<tag>-x86_64-apple-darwin.tar.gz` and its SPDX SBOM in addition
to the four schema-version-1 targets. On an Intel Mac, install from a
verified release whose manifest lists `x86_64-apple-darwin`, and validate
the archive against both the manifest and `SHA256SUMS`. Neither schema
covers Linux musl or Windows ARM64.

After installation, follow [Getting started](../getting-started/README.md). Installation does not attach a repository or approve work. AI Cockpit records scope, verification evidence, and human decisions; it does not replace code review, provider permissions, production isolation, or organization security controls.

## Maintainer procedures

### Outcome presentation

The reader-facing `work-item outcome` command now defaults to a deterministic
four-part summary: Result, Key changes, Remaining uncertainty, and Human next
step. The complete audit handoff remains available with `--view full` (or MCP
`view: "full"`). This is a presentation-only change: machine JSON, validation,
authorization, exit codes, and persisted evidence are unchanged. No user-study
or risk-reduction benefit is claimed by this release note.

### Parallel verification

Independent validation nodes and CI jobs may run
concurrently only when they share an immutable input identity, have no
producer-consumer dependency, and use isolated outputs with bounded resource
use. Work Item lifecycle changes and shared-state mutations remain serialized;
the ordinary single-Work-Item serial path remains supported. Parallel
eligibility does not promise a fixed wall-clock speedup.

If the provider reports `immutable: false`, verify the tag, peeled commit, manifest, checksums, archive digests and acceptance receipt together. Failed tags remain reserved.

### CI quality and Runtime shadow boundary

CI uses versioned `repository_gate_manifest.json` as the canonical gate set. A
typed receipt selects cumulative `light`, `standard`, or `strict` coverage from
changed paths, Contract risk, and workflow stage. Unknown, release-owned,
high-risk, merge, and release inputs fail closed to `strict`. The runner
validates Git revisions, Contract and manifest digests, then executes only the
receipt's ordered gate IDs; it cannot accept an arbitrary command instead.

Release source quality always requests `strict`. Manifest-owned Cargo gates use
deterministic package-by-package tests, while CI and release upload both route
and gate receipts. `.gitattributes` excludes `.ai` and generated roots from the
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

### Before you start

You need a published, identity-bound Release, a repository path, and a matching
archive for your operating system. Homebrew installation requires Homebrew;
manual verification uses `shasum` and `awk` on macOS/Linux, and PowerShell on
Windows. `gh attestation verify` is an optional additional provenance check.

### Publishing a candidate

#### Typed ReleasePlan boundary

Every release dispatch is first resolved into one versioned, identity-bound
`ReleasePlan` by `ai-cockpit __resolve-release-plan` from the trusted workflow checkout. The resulting envelope contains the
mode, source and governance identities, allowed stages, transitions, and a
`planDigest`; later jobs consume its projected mode and never re-infer a route
from raw dispatch flags. The supported modes are `normal_release`,
`post_release_acceptance`, `close_only`, and
`independent_public_acceptance`.

Publication from an older repository history is not a supported dispatch route.
Post-release and close-only recovery bind the prior run identity in the same
plan. There is no version-specific or temporary release exception. If a
workflow needs a new recovery route, add a reviewed mode or schema migration
to the typed plan first; do not bypass the plan with an ad-hoc input.

Publication and post-release recovery also require a complete `resourceContext`
on the selected Work Item before build or public acceptance starts. The cheap
preflight emits one `release-lifecycle-handoff.json` containing the
`planDigest`, Work Item/Contract binding, and the exact candidate Runtime
version and digest. The close barrier consumes that artifact and fails with
`governance_binding_failed` when it is missing or does not match the plan;
failed or historical evidence is not rewritten.

Publication is started by an explicit workflow dispatch after the reviewed
Work Item is merged and the default branch is synchronized. Create the
annotated tag, push it as an immutable input, then dispatch the workflow with
the governing Work Item identity. Do not use `gh release create`, because it
can create a provider Release and a lightweight tag before the workflow has
verified the candidate. Omit `from_tag` only for the first full release:
the workflow must verify that the current repository has no published predecessor.
All installation, authorization, and artifact checks still apply.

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

The tag push does not start publication. The dispatch-only workflow rejects a
missing or lightweight tag, an already existing provider Release unless its
identity is verified for recovery, a missing Work Item identity, or a tag whose
peeled commit is not the reviewed source commit. A failed publication reserves
its tag permanently; the next candidate advances one patch version.

For an Intel-only macOS Release, use `publish_intel_candidate=true` in place
of `publish_candidate=true`. The workflow requires an annotated tag with no existing Release and the
nearest stable public predecessor with an Intel archive. It checks
native Intel installation and N−1 before creation, then checks public install
and upgrade receipts before close. The Release contains only the Intel archive,
its SPDX SBOM, the manifest and checksums. It leaves the global latest Release
and the common Homebrew tap untouched. Use `stage_intel_candidate=true` to
run candidate acceptance alone.

#### Candidate preflight before the tag

The tag freezes the release source: the workflow reads the tag's peeled commit and a failed tag is reserved
permanently, so run the cheap tier of the strict release route against the candidate **before** `git tag -a`:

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

### Primary macOS installation

When the maintained Homebrew tap is available, install the Formula from the
published release line:

Set TAP to the tap identified by the release publisher.

```bash
brew install "$TAP/ai-cockpit"
ai-cockpit --version
brew test "$TAP/ai-cockpit"
```

Upgrade and uninstall are:

```bash
brew update
brew upgrade "$TAP/ai-cockpit"
brew uninstall ai-cockpit
brew untap "$TAP"                 # optional
```

A Formula generated from a schema-version-1 manifest supports Apple Silicon.
A schema-version-2 Formula selects the Apple Silicon or Intel archive and
checksum on the matching Mac. The generated Formula is macOS-only. Use an
Intel Formula only after verifying the corresponding published Release assets.

### Verify a Release asset

Download the archive, `release-manifest.json`, and `SHA256SUMS` from the same
published GitHub Release. The release checksum file covers the archive/SBOM
files, so validate the exact archive you downloaded:

```bash
archive="ai-cockpit-v2.0.0-aarch64-apple-darwin.tar.gz"
expected="$(awk -v name="$archive" '$2 == name {print $1}' SHA256SUMS)"
actual="$(shasum -a 256 "$archive" | awk '{print $1}')"
test -n "$expected" && test "$expected" = "$actual"
gh attestation verify "$archive" \
  --repo OWNER/REPOSITORY
```

If you use GitHub CLI after the Release exists, the equivalent download is:

```bash
archive="ai-cockpit-v2.0.0-aarch64-apple-darwin.tar.gz"
gh release download v2.0.0 --repo OWNER/REPOSITORY \
  --pattern "$archive" --pattern release-manifest.json --pattern SHA256SUMS
```

The filename, target, checksum, manifest, and attestation subject must agree.
Do not treat an upload or a semantic tag alone as installation evidence.
CLI and MCP `verify` JSON expose `runtimeVersion` and `runtimeDigest` as Runtime
identity facts. The post-release acceptance harness—not the Core by itself—must
bind those fields to the downloaded public binary before accepting release
evidence; a caller using the JSON outside that harness owns the comparison.

#### Artifact-bound SBOM policy for later candidates

SHA256SUMS covers each archive and its target-specific SBOM.
Each target-named SPDX 2.3 document retains the dependency scan and adds one
release-archive Package plus one release-binary File. `DOCUMENT DESCRIBES` the
Package, the Package `CONTAINS` the File, and both nodes carry the nonzero
SHA-256 calculated from the actual staged archive and executable member. A
wrong target, version, filename, digest, node cardinality, or relationship
fails before candidate aggregation. The source dependency scan or an SBOM
filename alone is never adopter acceptance.

The public inventory contains the archive and target SBOM for each release target, plus `release-manifest.json`, `ai-cockpit.rb`, and `SHA256SUMS`. The manifest binds the target artifacts. `SHA256SUMS` binds them, the manifest, and the Formula exactly once in stable filename order. The final provenance covers the entire inventory, including `SHA256SUMS`.
An extra build-named SBOM, other orphan publishable file, duplicate checksum
entry, missing entry, or digest mismatch fails closed. Existing staged/public
adopter acceptance and attestation gates remain downstream of this validation.

### Post-release adopter acceptance

Before publication, `staged_adopter_acceptance` binds the downloaded candidate
archive, manifest, and checksums to source `HEAD`, runs the canonical adopter
lifecycle and isolation checks, and proves cleanup. A separate
`staged_adopter_upgrade_acceptance` runs the previous public Release against
that staged target. Publication depends on both. Their receipts say
`stagedCandidate: true` and `releasePublished: false`; they do not rewrite
provider Release truth.

Persisted adopter acceptance baseline: `aarch64-apple-darwin`. Establish this baseline for each published version using its repository-persisted public-binary acceptance receipt.

For the release under review, hosted Linux (`x86_64-unknown-linux-gnu`) and Apple Silicon (`aarch64-apple-darwin`) each require their own target-specific acceptance receipt.

```bash
"$COCKPIT_RELEASE_BIN" adopter-acceptance \
  --repository OWNER/REPOSITORY \
  --tag v2.0.0 \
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
  --to-tag v2.0.0 \
  --target aarch64-apple-darwin \
  --output ./release-adopter-upgrade-acceptance
```

This proves old-adopter detection, review-gated migration, byte-preserved
history, continued operation, and isolated repository/runtime identity. It is
post-release evidence and must never be replaced by a source build or used to
rewrite Release truth. The migration acceptance artifact is maintained
separately from the adopter installation path.

Use a Runtime that supports the receipt fields required by the migration harness.

Before publication, the staged N-1 job uses a public N-1 archive and staged
candidate archive without a source build or arbitrary verification command.
After publication, the release workflow runs the public harness in a separate
`adopter_upgrade_acceptance` job after publication and the publication handoff.
For an explicit publication dispatch it resolves the immediately preceding
published semantic Release through the provider API. A first public Release records
`adopterAcceptance: not_applicable` with a checksummed receipt. Maintainers can
also trigger the workflow manually by supplying `from_tag`, `to_tag`, and an
optional `target`; manual dispatch consumes only those already-published
artifacts and never publishes a Release. The job uploads
`acceptance.json`, per-step JSON/stderr, both Runtime identity records, and
`SHA256SUMS` even when acceptance fails.

### Manual archive installation

macOS and Linux users download the matching `.tar.gz` and `SHA256SUMS`, choose
the exact Rust target, verify the archive, and place `ai-cockpit` in
`$HOME/.local/bin`:

```bash
target="aarch64-apple-darwin" # choose the target matching your machine
archive="ai-cockpit-v2.0.0-${target}.tar.gz"
expected="$(awk -v name="$archive" '$2 == name {print $1}' SHA256SUMS)"
actual="$(shasum -a 256 "$archive" | awk '{print $1}')"
test -n "$expected" && test "$expected" = "$actual"
mkdir -p "$HOME/.local/bin"
tar -xzf "$archive"
install -m 0755 ai-cockpit "$HOME/.local/bin/ai-cockpit"
case ":$PATH:" in
  *:"$HOME/.local/bin":*) ;;
  *) echo "Add $HOME/.local/bin to PATH before using ai-cockpit" >&2; exit 1 ;;
esac
"$HOME/.local/bin/ai-cockpit" --version
```

Windows users download the `.zip` and `SHA256SUMS`, compare the exact checksum,
extract it to a user bin directory, and add that directory to the user `PATH`:

```powershell
$archive = "ai-cockpit-v2.0.0-x86_64-pc-windows-msvc.zip"
$expected = Get-Content .\SHA256SUMS |
  Where-Object { ($_ -split '\s+')[1] -eq $archive } |
  ForEach-Object { ($_ -split '\s+')[0].ToLowerInvariant() }
$actual = (Get-FileHash .\$archive -Algorithm SHA256).Hash.ToLowerInvariant()
if ([string]::IsNullOrWhiteSpace($expected) -or $actual -ne $expected) { throw "Archive checksum mismatch" }
$destination = Join-Path $env:USERPROFILE "bin"
New-Item -ItemType Directory -Force -Path $destination | Out-Null
Expand-Archive .\$archive $destination -Force
$userPath = [Environment]::GetEnvironmentVariable("Path", "User")
$userPath = if ([string]::IsNullOrEmpty($userPath)) { "" } else { $userPath }
if (($userPath -split ';') -notcontains $destination) {
  [Environment]::SetEnvironmentVariable("Path", ($userPath.TrimEnd(';') + ";" + $destination), "User")
}
$env:Path = "$destination;$env:Path"
& "$destination\ai-cockpit.exe" --version
```

### Rust developer fallback

Use this fallback after verifying the published tag identity.

After that publication, the workspace package must be selected explicitly:

```bash
cargo install --git https://github.com/OWNER/REPOSITORY.git \
  --tag v2.0.0 --locked --root "$HOME/.local" \
  --bin ai-cockpit cockpit-cli
"$HOME/.local/bin/ai-cockpit" --version
cargo uninstall --root "$HOME/.local" cockpit-cli
```

### Rollback

For rollback, download a named prior Release archive and verify its manifest and
digest before replacing the installed binary manually. The unversioned Homebrew
Formula tracks the current release; it is not a rollback selector.

Release publication has two deliberately separate identities: the immutable tag
and its peeled source commit identify the artifact, while the workflow dispatch
commit identifies the orchestration code. The workflow validates the local tag
against the remote peeled tag before expensive work and records both identities;
it must never require them to be the same or rewrite an existing tag.

### MCP and repository attachment

Start the local MCP adapter from the installed runtime with an explicit repository:

```bash
ai-cockpit mcp --repo /path/to/attached-repository
```

Installation and repository attachment are separate operations. Attach only
after reviewing the target Work Item:

```bash
ai-cockpit attach --repo /path/to/repository
```

For a person-facing MCP result, call `work_item_outcome` with an explicit
`workItemId` and optional `language`. Its text content is the same human
handoff as the CLI; `work_item_get` remains a raw machine lookup.

An illustrative MCP client configuration is:

```json
{
  "mcpServers": {
    "ai-cockpit": {
      "command": "ai-cockpit",
      "args": ["mcp", "--repo", "/path/to/attached-repository"]
    }
  }
}
```

Client configuration keys vary; the important contract is the installed binary,
the `mcp` subcommand, and an explicit repository path. Installation itself
does not attach or mutate a repository.
