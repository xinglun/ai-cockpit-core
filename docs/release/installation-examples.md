---
author: Ray
title: "Install published AI Cockpit packages"
description: "Choose the package for your platform, verify the manifest and archive, then install or locate the executable."
audience:
  - adopter
  - maintainer
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
keywords: [ai-cockpit, installation, release, homebrew, mcp]
---

# Install published AI Cockpit packages

[Distribution and maintainer procedures](distribution.md) · [日本語](installation-examples.ja.md) · [简体中文](installation-examples.zh-CN.md)

## Version-matched installation examples

Replace `<version>` with the selected version without its leading `v`. Start at the trusted publisher's GitHub repository and select the published Release for that exact tag. Use the table to choose by native OS and CPU; do not infer support from the tag alone.

A schema-version-2 manifest lists all five targets. A schema-version-3 manifest lists one target and has no Homebrew Formula: use it only when your target is listed. A historical schema-version-1 release does not include Intel macOS. Linux requires glibc; Windows ARM64 and Linux musl are not listed targets.

| Target | Example archive for `v<version>` |
| --- | --- |
| Apple Silicon macOS | `ai-cockpit-v<version>-aarch64-apple-darwin.tar.gz` |
| Intel macOS | `ai-cockpit-v<version>-x86_64-apple-darwin.tar.gz` |
| Linux ARM64 (GNU) | `ai-cockpit-v<version>-aarch64-unknown-linux-gnu.tar.gz` |
| Linux x86_64 (GNU) | `ai-cockpit-v<version>-x86_64-unknown-linux-gnu.tar.gz` |
| Windows x86_64 | `ai-cockpit-v<version>-x86_64-pc-windows-msvc.zip` |

### Check the downloaded manifest and archive before extracting

1. From the same trusted Release, download your archive, `release-manifest.json`, and `SHA256SUMS` into a fresh local directory. Confirm that the Release tag resolves to the reviewed commit. Do not use a file from a different Release, a preview artifact, or a local source build.
2. In `SHA256SUMS`, find exactly one entry for `release-manifest.json` and one for the exact archive filename. Each digest must be a 64-character lowercase hexadecimal SHA-256. Use the checksum command under your platform below to compute the two local digests. Both must match their respective entries.
3. Open the verified manifest in a text editor. Check `schemaVersion`, `version`, `tag`, and that `commit` matches the Release tag's commit. In `artifacts`, find exactly one entry for the target and the exact `archive.filename` in the table. Compare `archive.bytes` to the downloaded file size in bytes and require `archive.sha256` to match both the checksum entry and the computed archive digest. Stop on missing, duplicated, unreadable, or inconsistent evidence; do not extract or install.
4. If you also verify provenance, use the publisher's documented attestation policy against that same repository and archive. A checksum comparison is an integrity check, not an independent provenance proof.

### macOS installation (Apple Silicon and Intel)

In the download directory, replace the quoted placeholder with the exact archive filename:

```text
shasum -a 256 release-manifest.json '<exact-archive-filename>'
```

After the checks above, extract the verified archive into a fresh directory and place its regular `ai-cockpit` executable in `$HOME/.local/bin`. Ensure that directory is on your PATH and confirm that `ai-cockpit --version` reports the selected version.

### Linux GNU installation (ARM64 and x86_64)

Use the native GNU archive for your CPU. In the download directory:

```text
sha256sum release-manifest.json '<exact-archive-filename>'
```

After the checks above, extract the verified archive into a fresh directory and place its regular `ai-cockpit` executable in `$HOME/.local/bin`. Ensure that directory is on your PATH and confirm that `ai-cockpit --version` reports the selected version.

### Windows x86_64 installation

Use the x86_64 ZIP. In the download directory, run this single Windows PowerShell command to display the hashes:

```text
Get-FileHash -Algorithm SHA256 -LiteralPath 'release-manifest.json','<exact-archive-filename>'
```

After the checks above, open the verified ZIP in File Explorer and extract it into a fresh directory. Place its regular `ai-cockpit.exe` in your user bin directory (for example, `%USERPROFILE%\bin`). If needed, add that directory to your user PATH through Windows settings and open a new terminal. Confirm that `ai-cockpit --version` reports the selected version.

After installation, follow [Getting started](../getting-started/README.md). Installation does not attach a repository or approve work. AI Cockpit records scope, verification evidence, and human decisions; it does not replace code review, provider permissions, production isolation, or organization security controls.
