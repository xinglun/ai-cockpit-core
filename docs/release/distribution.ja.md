---
author: AI Cockpit maintainers
title: "Release と配布"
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

# Release と配布

> ソースからインストールする場合は README の手順を使います。以下のコマンドには公開済みの成果物が必要です。`OWNER/REPOSITORY` を確認済みのリポジトリに置き換えてください。


## ソースバージョンに対応するインストール例

以下はソースバージョン v2.0.0 に対応する例です。公開済みまたは検証済みの宣言ではありません。公開アーカイブを利用するときは、マニフェストとアーカイブを SHA256SUMS で照合します。マニフェストには対象、ファイル名、バイト数、SHA-256 が記載されています。

v2.0.0 の schemaVersion 2 manifest には、次の五つの archive が含まれます。

| Target | v2.0.0 アーカイブの例 |
| --- | --- |
| Apple Silicon macOS | `ai-cockpit-v2.0.0-aarch64-apple-darwin.tar.gz` |
| Intel macOS | `ai-cockpit-v2.0.0-x86_64-apple-darwin.tar.gz` |
| Linux ARM64（GNU） | `ai-cockpit-v2.0.0-aarch64-unknown-linux-gnu.tar.gz` |
| Linux x86_64（GNU） | `ai-cockpit-v2.0.0-x86_64-unknown-linux-gnu.tar.gz` |
| Windows x86_64 | `ai-cockpit-v2.0.0-x86_64-pc-windows-msvc.zip` |

install 前に、Apple Silicon macOS command は release-manifest.json が v2.0.0 用で aarch64-apple-darwin artifact を記載しているか確認します。次に archive の実測 SHA-256 を manifest と SHA256SUMS の値に照合します。curl、Python 3、shasum、awk、tar、install が必要です。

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

シェルから実行ファイルが見つからない場合は `$HOME/.local/bin` を PATH に追加します。

現在の Release ワークフローは全ターゲットを公開します。オフラインの単一プラットフォームプレビューは、型付き計画の `publishTarget` と検証済みの全体バンドルから schema v3 の成果物を生成します。新しいディレクトリには対象のアーカイブ、SPDX SBOM、マニフェスト、`SHA256SUMS` だけを配置し、Homebrew Formula は生成しません。公開や既存タグの更新は行いません。ワークフローの `target` 入力はアップグレード受け入れの対象を選びます。

### Linux GNU install（ARM64、x86_64）

Linux archive は GNU libc（glibc）向けです。musl には対応していません。以下の command は machine architecture に合う v2.0.0 artifact を選び、release-manifest.json と SHA256SUMS に SHA-256 を照合してから $HOME/.local/bin に install します。curl、Python 3、sha256sum、tar、install が必要です。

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

新しい terminal でも使う場合は、$HOME/.local/bin を shell の起動時 PATH に追加してください。

### Windows x86_64 install

次の PowerShell command は公開済み SHA-256 と archive を照合し、ai-cockpit.exe を user bin directory に install して、その directory を user PATH に追加します。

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

schemaVersion 1 の manifest に Intel macOS 向け archive はありません。schemaVersion 2 の候補には、`x86_64-apple-darwin` 向けの `ai-cockpit-<tag>-x86_64-apple-darwin.tar.gz` と対応する SPDX SBOM も必要です。Intel Mac では、そのターゲットを明記した検証済み Release から取得し、manifest と `SHA256SUMS` の両方で archive を照合してください。いずれの schema も Linux musl と Windows ARM64 には対応していません。

install 後は[Getting started](../getting-started/README.ja.md)を参照してください。install は repository を attach せず、work を approval しません。AI Cockpit は scope、verification evidence、human decision を記録します。code review、provider permission、production isolation、組織の security control は別途必要です。

## メンテナー向けの手順

### Outcome の表示

人間向け `work-item outcome` は、結果、主な変更、残る不確実性、人間の次のアクションから成る決定的な四つの summary を既定で表示します。
完全な audit handoff は `--view full`（MCP は `view: "full"`）で取得できます。これは presentation-only の変更であり、machine JSON、検証、権限、exit code、永続化 evidence は変更しません。
この release note は user study や risk reduction の効果を主張しません。

### 並列検証

検証ノードと CI ジョブは、入力の識別子が不変で依存関係がなく、出力とリソースが分離されている場合に並列実行できます。作業項目の状態遷移と共有状態への書き込みは直列に実行します。

プロバイダーが `immutable: false` を返す場合は、タグ、タグが指すコミット、マニフェスト、チェックサム、アーカイブのダイジェスト、受け入れ検証の記録を照合します。失敗したタグは予約したままにします。

### CI quality gate と Runtime shadow の境界

CI は versioned `repository_gate_manifest.json` を canonical gate set とします。型付き
receipt は changed paths、Contract risk、workflow stage から累積的な `light`、
`standard`、`strict` coverage を選択します。unknown、release-owned、high-risk、merge、
release inputs は `strict` へ fail closed します。runner は Git revisions、Contract と
manifest digest を検証し、receipt の順序付き gate ID だけを実行します。任意 command
で置換できません。

release source quality は常に `strict` を要求します。manifest-owned Cargo gates は
deterministic package-by-package tests を使い、CI と release は route/gate receipts を
upload します。`.gitattributes` は source archive から `.ai` と generated roots を除外し、
Cargo sources と lockfile を保持します。

`cockpit-runtime-shadow-policy --execute` のレシートは、ルートジョブで検証した Runtime と
`verify --command git --args version` による実行確認の結果を示します。選択された
リポジトリプロファイル、Work Item の証拠、影響グラフの検証完了を示すものではありません。
PR では、クローズ済み Work Item の文書反映と状態整合性にマージ後の同期された記録が
必要なため、両方を `not_applicable`（`deferred_until_synchronized_main`）と記録します。
ほかの選択されたゲートは引き続き実行します。

Rust ソース配布物には参照元プロジェクトの `Makefile.ai` を含めません。リリースは
`.gitattributes` で保持する Cargo ソースとロックファイルからビルドします。

### Candidate の公開

#### 型付き ReleasePlan の境界

すべての release dispatch は、信頼済み workflow checkout の
`ai-cockpit __resolve-release-plan` で、versioned かつ identity-bound な
`ReleasePlan` に解決します。envelope には mode、source/governance identity、許可された
stage、transition、`planDigest` が含まれます。後続 job はその plan の mode projection だけを
使い、raw dispatch flag から route を再推論しません。対応する mode は
`normal_release`、`post_release_acceptance`、`close_only`、
`independent_public_acceptance` です。

旧履歴からの公開を開始する dispatch 入口はありません。
post-release acceptance と close-only recovery は同じ plan に prior workflow run identity を
束縛します。version 固有の temporary release exception はありません。新しい recovery route
が必要になった場合は、先に型付き plan に reviewed mode または schema migration を追加し、
ad-hoc input で plan を bypass しないでください。

公開と post-release recovery では、build または public acceptance の開始前に、選択された
Work Item に完全な `resourceContext` が必要です。安価な preflight は `planDigest`、Work Item/
Contract、候補 Runtime の正確な version と digest を束縛した
`release-lifecycle-handoff.json` を一つ生成します。close barrier はこの artifact を消費し、
欠落または plan との不一致を `governance_binding_failed` として失敗させます。失敗した証拠や
historical evidence は書き換えません。

レビュー済み Work Item を merge し default branch を同期した後、明示的な workflow dispatch で公開を開始します。
annotated Git tag を不変の入力として先に push し、dispatch に governance Work Item identity を指定します。
workflow の検証前に provider Release と lightweight tag を作成する可能性があるため、`gh release create` は使わないでください。
`from_tag` を省略できるのは、現在のリポジトリに公開済みの前版がないと確認できる初回の全対象リリースだけです。インストール、権限、成果物の検証は省略しません。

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

tag の push だけでは公開を開始しません。dispatch-only workflow は lightweight tag、Work Item identity
の欠落、identity 検証に失敗した既存 provider Release、または peeled commit がレビュー済み source commit
と一致しない tag を拒否します。公開失敗後の tag は永久に保持され、次の candidate は patch version を一つ進めます。

Intel Mac 専用の Release を公開するには、`publish_candidate=true` の代わりに
`publish_intel_candidate=true` を使います。既存 Release がない annotated tag と Intel アーカイブを
含む直前の安定公開版が必要です。公開前に Intel 実機でインストールと N−1 を検証し、
終了前に公開インストールとアップグレードの証跡を確認します。公開資産は Intel
アーカイブ、SPDX SBOM、マニフェスト、チェックサムです。全体の latest と共通 Homebrew
tap は維持されます。候補検証だけを行う場合は `stage_intel_candidate=true` を使います。

#### tag を作る前の候補プリフライト

tag は release source を凍結します。workflow は tag の peeled commit を読み、失敗した tag は永久に保持されます。そのため
`git tag -a` の**前**に、候補に対して strict release route の軽量層を実行します。

```bash
cargo run --locked -p cockpit-cli --bin ai-cockpit -- __candidate-preflight --repo . --candidate <finish commit> \
  --work-item <WI> --to-tag vX.Y.Z --gate-plan-bin <Runtime> [--archive <archive commit>]
```

route が runtime-shadow gate を選んでいる場合は、同じ Rust コマンドに
`--runtime-shadow-policy-bin /absolute/path/to/cockpit-runtime-shadow-policy` と
`--runtime-shadow-policy-sha256 <信頼済みビルドの SHA-256>` を追加できます。
バイナリとダイジェストは同じ信頼済みビルドから取得します。このローカル実行では、ホストされた成果物の出所は検証されません。

候補の事前検証は、リポジトリの前置チェックが成功してから続行します。依存関係が許し、複数の CPU を利用できるときだけ、独立した前置チェックとワークフローの回帰検証を 1 本の別レーンで順番に実行し、他の候補チェックと重ねます。コマンド、失敗時の停止、タイムアウト、報告順は変わりません。

`__candidate-preflight` は、ワークスペースのソフトウェアバージョン（および `Cargo.lock` のワークスペースパッケージ）が目標 tag と異なる候補も拒否します。したがって `vX.Y.Z` に対する結論は、必ず `X.Y.Z` を持つ候補に対応します。

このツールは tag を作成・移動・削除せず、リポジトリにも書き込みません。tag の状態（`absent`、候補に束縛された `bound`、
別の commit を指す、または lightweight tag の `reserved`）を報告し、manifest の定義どおりに軽量 gate を実行し、実行しなかった
重い gate を列挙し（`source_quality` では引き続き実行され、ここでは主張しません）、archive commit を与えた場合は finish から
archive への遷移を検証します。さらに `source_quality` が最初に実行する Contract-aware gate（宣言した scope、レビュー、route）も評価し、宣言範囲外の変更 path があればリリース全体が阻止されます。scope の修正は `work-item amend` でしかできず、checkpoint 後は明示的な人間レビューが必要で、archive 後は不可能です。そのため開始時に Work Item 自身の文書投影を scope に含め、内容をコミットした直後、検証の前にプリフライトを実行します。候補を変更すると verification evidence は失効します。Work Item が active のうちに修復します。
`retry` recovery decision で再度開き（archive 前の `checkpointed` または `finish_ready` のみ）、再検証・再 finish し、プリフライトを
やり直します。archive と tag push の後は source が凍結され、修復後の候補を peel しない tag は予約されたまま残り、次の候補は
patch version を一つ進めます。provider Release のない tag は未公開の予約候補であり、installation baseline ではありません。

### 開始前

公開済みの identity-bound Release、対象 repository path、OS に合う archive が必要です。Homebrew install
には Homebrew、macOS/Linux の manual verification には `shasum` と `awk`、Windows には PowerShell
を使います。`gh attestation verify` は追加の provenance check として任意です。

### macOS の primary install

maintained Homebrew tap が利用可能になった後、公開済み release line の Formula を install します。

公開先が案内する tap を TAP に設定します。

```bash
brew install "$TAP/ai-cockpit"
ai-cockpit --version
brew test "$TAP/ai-cockpit"
```

Upgrade と uninstall：

```bash
brew update
brew upgrade "$TAP/ai-cockpit"
brew uninstall ai-cockpit
brew untap "$TAP"                 # optional
```

schemaVersion 1 の manifest から生成された Formula は Apple Silicon に対応します。schemaVersion 2 では、Mac のアーキテクチャに合わせて Apple Silicon または Intel の archive とチェックサムを選びます。Formula は macOS 専用です。Intel 向け Formula は、対応する公開 Release の資産を検証してから使用してください。

### Release artifact の verify

同じ公開済み GitHub Release から archive、`release-manifest.json`、`SHA256SUMS` を取得します。
公開済みチェックサムには複数の成果物が含まれるため、ダウンロードしたアーカイブに対応する項目を照合します。

```bash
archive="ai-cockpit-v2.0.0-aarch64-apple-darwin.tar.gz"
expected="$(awk -v name="$archive" '$2 == name {print $1}' SHA256SUMS)"
actual="$(shasum -a 256 "$archive" | awk '{print $1}')"
test -n "$expected" && test "$expected" = "$actual"
gh attestation verify "$archive" --repo OWNER/REPOSITORY
```

Release 公開後は GitHub CLI で正確な 3 ファイルを取得することもできます。

```bash
archive="ai-cockpit-v2.0.0-aarch64-apple-darwin.tar.gz"
gh release download v2.0.0 --repo OWNER/REPOSITORY \
  --pattern "$archive" --pattern release-manifest.json --pattern SHA256SUMS
```

Filename、target、checksum、manifest、attestation subject は一致しなければなりません。
Upload や semantic tag だけでは install の完了 evidence になりません。
CLI と MCP の `verify` JSON は `runtimeVersion` と `runtimeDigest` という Runtime identity fact を返します。
公開後の acceptance harness（Core 自体ではありません）が Release evidence を受け入れる前に、公開 download binary の
identity と結び付けます。harness 外で JSON を使う場合の比較責任は caller にあります。

#### 以降の candidate に対する artifact-bound SBOM policy

SHA256SUMS は各アーカイブと対象ごとの SBOM をカバーします。
各 target-named SPDX 2.3 document は dependency scan を保持し、一つの release-archive
Package と一つの release-binary File を追加します。`DOCUMENT DESCRIBES` は Package を指し、
Package は File を `CONTAINS` します。両 node は実際の staged archive と executable member
から計算した nonzero SHA-256 を保持します。target、version、filename、digest、node cardinality、
relationship のいずれかが違えば candidate aggregation 前に失敗します。source dependency scan
や SBOM filename だけを adopter acceptance として扱うことはできません。

公開ファイルには各リリース対象のアーカイブと対象別 SBOM、および `release-manifest.json`、`ai-cockpit.rb`、`SHA256SUMS` が含まれます。マニフェストは各対象の成果物を記録します。`SHA256SUMS` はその成果物、マニフェスト、Formula をファイル名順に一度ずつ記録します。最終的な provenance は `SHA256SUMS` を含む公開ファイル全体を対象とします。
追加の build-named SBOM、その他の orphan publishable file、checksum entry の
duplicate/missing、digest mismatch は fail closed です。既存の staged/public adopter acceptance
と attestation gate はこの validation の downstream に残ります。

### Post-release adopter acceptance

publication 前に `staged_adopter_acceptance` は download 済み candidate archive、manifest、
checksums を source `HEAD` に bind し、canonical adopter lifecycle、isolation checks、cleanup
proof を実行します。別の `staged_adopter_upgrade_acceptance` は直前の public Release から
staged target への upgrade を行います。publish は両 job に依存します。receipt は
`stagedCandidate: true` と `releasePublished: false` を記録し、provider Release truth を
書き換えません。

永続化された adopter acceptance baseline: `aarch64-apple-darwin`。公開バージョンごとに、その公開バイナリに対して検証し、リポジトリに保存した受け入れ記録でベースラインを確定します。

対象リリースの受け入れ検証では、ホスト型 Linux（`x86_64-unknown-linux-gnu`）と Apple Silicon（`aarch64-apple-darwin`）のそれぞれに、そのターゲットに対応する受け入れ記録が必要です。

#### N-1 スキーマ移行の受け入れ検証

`PREVIOUS_RELEASE_TAG` には今回のリリース計画で確認した前回の公開タグを設定します。

直前の公開版と対象版で実行します。スキーマが同じ場合、ハーネスは互換性を確認したうえで `migrationState: not_required` を記録します。

Linux または macOS ではビルド済みのツールを使います。Windows のローカルドライブでは、ターゲット `x86_64-pc-windows-msvc` で `cockpit-release.exe adopter-upgrade-acceptance` を使います。クリーンアップ記録には種類を明示した Win32 ディレクトリ識別子が入ります。従来の Git Bash のクリーンアップ記録から再開するには、その記録を作成したバージョンの Git Bash 用アップグレードツールを使います。

```bash
cockpit-release adopter-upgrade-acceptance \
  --repository OWNER/REPOSITORY \
  --from-tag "${PREVIOUS_RELEASE_TAG:?set the verified predecessor tag}" \
  --to-tag v2.0.0 \
  --target aarch64-apple-darwin \
  --output ./release-adopter-upgrade-acceptance
```

旧 adopter の検出、レビュー承認付き migration、履歴 bytes の保持、継続動作、
repository/runtime identity の隔離を検証する公開後 evidence である。source build で
代用したり Release truth を書き換えたりしてはならない。
Migration acceptance artifact は adopter の installation path とは分離して管理します。

移行ハーネスに必要な記録フィールドをサポートする Runtime を使います。

publication 前の staged N-1 job は public N-1 archive と staged candidate archive を使い、
source build や任意 verification command に置換しません。publication 後、release workflow は
publication handoff の後に独立した
`adopter_upgrade_acceptance` job でこの harness を実行します。明示的な publication dispatch では provider
API から直前の published semantic Release を解決します。最初の public Release では checksum
付き receipt に `adopterAcceptance: not_applicable` を記録します。maintainer は `from_tag`、
`to_tag`、任意の `target` を指定して workflow を手動実行することもできます。manual dispatch
は既に公開された artifact だけを消費し、Release を publish しません。失敗時も
`acceptance.json`、step ごとの JSON/stderr、両方の Runtime identity、`SHA256SUMS` を upload
します。

```bash
"$COCKPIT_RELEASE_BIN" adopter-acceptance \
  --repository OWNER/REPOSITORY \
  --tag v2.0.0 \
  --target aarch64-apple-darwin \
  --output ./release-adopter-acceptance
```

Harness は指定した public Release だけを download し、展開した binary を SHA-256 で pin します。isolated Cargo adopter を作成し、
attach/profile/Agent doctor、`first-adopter-smoke` の `not_ready`、Work Item lifecycle、evidence reuse を検証し、`acceptance.json` と
`SHA256SUMS` を出力します。workspace や local Runtime binary は使いません。post-release acceptance が失敗しても
`releasePublished: true` と `adopterAcceptance: failed` を記録し、公開済み Release を書き換えません。second technology stack は別の Work Item です。

この post-release receipt の lifecycle close は完全な structured Human Decision でなければなりません。harness は actor、authority source、reason、evidence reference、policy reference、決定時刻、resume condition を要求します。通常ファイルかつ symlink ではない `.ai/decisions/<work-item>.close.json` を acceptance artifact にコピーし、adopter の `repositoryId`、Work Item ID、decision digest、検証結果を含む binding record を生成します。close receipt の欠落、foreign、必須項目不足、identity 不一致は fail closed となり、公開済み Release を未公開へ書き戻すことはありません。

old Work Item と new Work Item の close 前に、harness は Runtime の resource-finalization boundary も実行します。`finalize-plan` が verification 前に fixture の branch/worktree context を bind します。archive 後、harness は fixture branch の archive 記録を commit し、存続する control worktree へ fast-forward した後、対象 branch と worktree を削除し、`disposition: deleted` の `finalize` と `finalize-verify` を記録します。これは表示だけの手順ではなく、resource が retain された場合に `close` が fail closed になる実際の lifecycle 要件です。

receipt の出力を確定した後、success、failure、interrupt のすべての経路で、検証済みの一時 `run_root` だけを削除します。
`cleanup.json` と `acceptance.json` の `cleanupState` / `cleanupError` が結果を記録します。cleanup failure は
fail closed とし、プロセスは non-zero で終了して receipt は `adopterAcceptance: failed` になりますが、
`releasePublished` は true のまま維持し、公開済み Release を未公開に書き戻しません。
target と platform は明示的に保持し、target として Linux x86_64 を選んだ場合も同じ基準で検証します。

N-1 harness は upgrade acceptance と cleanup の両方が成功した場合だけ zero を返し、未設定の exit status を成功として扱いません。

isolation receipt には file、directory、symlink、metadata、digest の typed before/after manifest を含めます。
HOME と XDG_CONFIG_HOME は write forbidden root、TMPDIR と CARGO_HOME は allowed Runtime-write root として
明示的に分類され、global configuration write と取り違えないよう記録します。

公開と N-1 の両 harness は隔離環境に入る前に host の `RUSTUP_HOME` と active toolchain を解決し、
`RUSTUP_TOOLCHAIN` を明示的に渡します。解決できない場合は暗黙の Rust toolchain download を拒否します。

Release 後に configuration や documentation の version が取り残されないように、manifest-backed strict
repository gate が Rust `cockpit-cli` の version consistency precheck を実行します。source check は三言語の
route と archive example を検証します。公開後は Rust `cockpit-release` check が公開 Release の manifest と
asset name を検証します。過去の N-1 reference は明示的に保持され、current baseline と混同されません。

CI と release workflow の action はすべて full commit SHA に pin しています。Node を使う action は公式の
stable Node24-compatible baseline を使い、`cockpit-action-runtime-policy` が両 workflow の stale、
unpinned、missing ref を fail closed で検査します。将来 action runtime を更新するときは、この policy と
この release note を同時に更新します。

### Manual archive install

macOS/Linux では対応する `.tar.gz` と `SHA256SUMS` を download し、Rust target を選び、archive を
verify してから `ai-cockpit` を `$HOME/.local/bin` に置きます。

```bash
target="aarch64-apple-darwin" # machine に合う target を選ぶ
archive="ai-cockpit-v2.0.0-${target}.tar.gz"
expected="$(awk -v name="$archive" '$2 == name {print $1}' SHA256SUMS)"
actual="$(shasum -a 256 "$archive" | awk '{print $1}')"
test -n "$expected" && test "$expected" = "$actual"
mkdir -p "$HOME/.local/bin"
tar -xzf "$archive"
install -m 0755 ai-cockpit "$HOME/.local/bin/ai-cockpit"
case ":$PATH:" in
  *:"$HOME/.local/bin":*) ;;
  *) echo "$HOME/.local/bin を PATH に追加してから ai-cockpit を使ってください" >&2; exit 1 ;;
esac
"$HOME/.local/bin/ai-cockpit" --version
```

Windows では `.zip` と `SHA256SUMS` を download し、checksum を比較してから user bin directory に展開し、
その directory を user `PATH` に追加します。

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

公開されたタグの識別情報を確認した後にこの方法を使います。Workspace は複数 package を含むため `cockpit-cli` を明示します。

```bash
cargo install --git https://github.com/OWNER/REPOSITORY.git --tag v2.0.0 --locked --root "$HOME/.local" --bin ai-cockpit cockpit-cli
"$HOME/.local/bin/ai-cockpit" --version
cargo uninstall --root "$HOME/.local" cockpit-cli
```

### Rollback

Rollback では、名前付きの過去 Release archive を取得し、manifest と digest を verify してから binary を
手動で置き換えます。Version を持たない Homebrew Formula は current release を追跡するため、
rollback selector ではありません。

リリース公開では、二つの識別子を意図的に分離します。不変な tag とその
peeled source commit は成果物を識別し、workflow dispatch commit は実行系の
コードを識別します。高コストな処理の前にローカル tag とリモートの peeled
tag を検証して両方を記録し、両者を同一に要求したり既存 tag を書き換えたりしません。

### MCP と repository attach

Installed runtime から repository を明示して local MCP adapter を起動します。

```bash
ai-cockpit mcp --repo /path/to/attached-repository
```

Install と repository attach は別操作です。対象 Work Item を review してから明示的に実行します。

```bash
ai-cockpit attach --repo /path/to/repository
```

人間向けの MCP result が必要な場合は、明示的な `workItemId` と任意の `language` で `work_item_outcome` を
呼び出します。text content は CLI と同じ human handoff であり、`work_item_get` は raw machine lookup のままです。

MCP client configuration の例です（client ごとに configuration key は異なります）。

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

重要な contract は installed binary、`mcp` subcommand、明示的な repository path です。Install 自体は
attach や repository mutation を行いません。
