---
author: AI Cockpit maintainers
title: "Release と配布"
description: "Release 手順。公開前の導入は source install のみ。"
audience:
  - adopter
  - maintainer
status: current
authority: translation
canonical: docs/release/distribution.md
lastVerifiedBy: documentation-acceptance
capabilityClaims:
  - release_distribution
keywords: [ai-cockpit, installation, release, homebrew, mcp]
---

# Release と配布

> ソースからインストールする場合は README の手順を使います。以下のコマンドには公開済みの成果物が必要です。`OWNER/REPOSITORY` を確認済みのリポジトリに置き換えてください。


## ソースバージョンに対応するインストール例

移動先: [ソースバージョンに対応するインストール例](installation-examples.ja.md#ソースバージョンに対応するインストール例).

### Linux GNU install（ARM64、x86_64）

移動先: [Linux GNU install（ARM64、x86_64）](installation-examples.ja.md#linux-gnu-installarm64x86_64).

### Windows x86_64 install

移動先: [Windows x86_64 install](installation-examples.ja.md#windows-x86_64-install).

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

Rust resolver は source、証拠、許可段階を `ReleasePlan` の `planDigest` に束縛します。プレビューを公開や close に昇格できません。

| Dispatch の経路 | 証拠と実行範囲 |
| --- | --- |
| Work Item 管理下の全対象公開（`normal_release`） | `publish_candidate=true` と `work_item_id` または `contract_path` を指定します。`resourceContext`、Contract、引き渡し証拠を使い、5 ターゲットを検証後に公開します。 |
| クリーンソースのプレビュー（`source_only_preview`） | `source_only_preview=true`、`to_tag`、`source_only_pull_request`、`source_only_ci_run` を指定。5 対象を検証し、公開・tag 作成・集約・close はしません。 |
| クリーンソースの全対象公開（`source_only_release`） | `publish_candidate=true`、同じ merge 済み PR と CI run、対象コミットの annotated `to_tag` を指定。Work Item・Contract・close なし。 |
| 対象を限定した macOS | `stage_intel_candidate=true` または `stage_apple_silicon_candidate=true` は 1 ターゲットのみステージング。公開・close なし。Work Item 証拠付き `publish_intel_candidate=true` のみが単一対象を公開します。フラグの併用は禁止です。 |
| 公開済み資産の確認と復旧 | `post_release_acceptance` は既存の引き渡し証拠を照合します。再ビルド・再公開なし。`close_only` は以前の成功した証拠を使います。`independent_public_acceptance` は公開済みの組を確認し、公開や Work Item の close は行いません。 |

#### クリーンな公開ソースのリリース

Rule ID: `release.clean-source`

検証済み source の provider 証拠が必要です。Work Item、Contract、復旧、run 再利用、対象限定と併用せず、旧履歴を使いません。`from_tag` は直前の安定版です。初回と確認できる場合だけ省略できます。

読み取り専用事前検査では source commit、merge 済み PR、通常 CI run、予定 tag を照合し、版・対象・tag 衝突・計画を表示します。プレビューは workflow artifact のみです。成功後、権限のある管理者または maintainer が annotated tag を作り、既定ブランチから正式実行します。タグは不変です。resolver は tag、権限、CI、checkout を再照合します。5 対象の品質・SBOM・ハッシュ・導入・公開を検証します。

#### Work Item 管理経路の dispatch

次は **Work Item 管理下の全対象公開** 専用です。レビュー・merge・既定ブランチ同期後、候補を annotated tag に固定し、push 後に dispatch します。`gh release create` は検証前に Release や軽量 tag を作るため使いません。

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

push だけでは公開しません。欠落した tag、lightweight tag、候補と異なる tag は拒否し、失敗した tag の移動や再利用は禁止します。

Intel 単一対象公開には、まだ Release のない annotated tag と Intel アーカイブを含む直前の安定公開版が必要です。公開前に Intel 実機でインストールと N−1 を検証し、close 前に公開インストールとアップグレードの証拠を確認します。公開資産は Intel アーカイブ、SPDX SBOM、マニフェスト、チェックサムです。全体の latest と共通 Homebrew tap は維持されます。オフラインの単一対象バンドルプレビューは別経路で、公開の権限は与えません。

#### tag を作る前の候補プリフライト

この節のコマンドは Work Item 管理下の候補用です。クリーンソースでは上記の workflow プレビューを使います。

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

公開済みの Release から OS・CPU に合うアーカイブを選び、[インストール例](installation-examples.ja.md)の手順で照合します。`gh attestation verify` による出所検証は任意です。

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

[インストール例](installation-examples.ja.md)に従い、同じ公開済み Release のマニフェストとアーカイブを展開前に照合します。同じ成果物の出所をさらに確認する場合は、検証した公開元リポジトリを指定します。

```text
gh attestation verify '<exact-archive-filename>' --repo OWNER/REPOSITORY
```

Release 公開後は GitHub CLI で正確な 3 ファイルを取得することもできます。

```bash
archive="ai-cockpit-v<version>-aarch64-apple-darwin.tar.gz"
gh release download 'v<version>' --repo OWNER/REPOSITORY \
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

全対象の公開 inventory は対象ごとのアーカイブと SBOM、`release-manifest.json`、`ai-cockpit.rb`、`SHA256SUMS` を含みます。単一対象には Formula は含まれません。マニフェストは対象の成果物を束縛します。`SHA256SUMS` は各成果物、マニフェスト、含まれる Formula を安定したファイル名順で 1 回だけ記録し、最終の出所証明は `SHA256SUMS` を含む公開 inventory を対象とします。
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
  --to-tag 'v<version>' \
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
`adopter_upgrade_acceptance` で実行します。全体公開の `from_tag` は、provider API で確定した
直前の安定公開版（draft・prerelease を除く）と一致させます。初回公開と確認できた場合に限り省略し、
`adopterAcceptance: not_applicable` を記録します。旧版ペアの独立検証は公開済み artifact のみを使い、
正式 N−1・公開・close には使いません。失敗時も
`acceptance.json`、step ごとの JSON/stderr、両方の Runtime identity、`SHA256SUMS` を upload
します。

```bash
"$COCKPIT_RELEASE_BIN" adopter-acceptance \
  --repository OWNER/REPOSITORY \
  --tag 'v<version>' \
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

OS とアーキテクチャに合う[ソースバージョンに対応するインストール例](#ソースバージョンに対応するインストール例)を使います。同じリリースのマニフェストと `SHA256SUMS` を照合し、チェックサムが欠けている場合や一致しない場合は展開・インストールしません。

### Rust developer fallback

公開されたタグの識別情報を確認した後にこの方法を使います。Workspace は複数 package を含むため `cockpit-cli` を明示します。

```bash
cargo install --git https://github.com/OWNER/REPOSITORY.git --tag 'v<version>' --locked --root "$HOME/.local" --bin ai-cockpit cockpit-cli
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
