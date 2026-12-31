---
author: Ray
title: "メンテナー向けリリース手順"
description: "検証、プレビュー、公開、公開後の確認を担当するメンテナー向けの手順です。"
audience:
  - maintainer
status: current
authority: canonical
verificationGate: docs_acceptance
capabilityClaims:
  - release_distribution
---

# メンテナー向けリリース手順

[English](maintainer-publication.md) · [简体中文](maintainer-publication.zh-CN.md)

## メンテナー向けの手順

### 作業ブランチとリリースブランチ

作業ブランチは CI が通過してから `main` にマージし、マージ済みブランチを整理します。更新した `main` からリリースブランチを切り、独立した全量検証とリリース固有の修正をそこで行います。公開版とダウンロードを確認した後、リリース修正を `main` に戻してブランチを整理します。PR、タグ、リリースの記録は残します。

### Outcome の表示

要約と完全な監査表示の切替は、[Outcome の読み方](../reference/outcome-report.ja.md)を参照してください。

### 並列検証

検証ノードと CI ジョブは、入力の識別子が不変で依存関係がなく、出力とリソースが分離されている場合に並列実行できます。作業項目の状態遷移と共有状態への書き込みは直列に実行します。

プロバイダーが `immutable: false` を返す場合は、タグ、タグが指すコミット、マニフェスト、チェックサム、アーカイブのダイジェスト、受け入れ検証の記録を照合します。失敗したタグは予約したままにします。

### CI quality gate と Runtime shadow の境界

登録済みのゲート manifest を基準とします。開発 CI は候補の実差分から影響を受ける検査を実行し、影響が不明なら保守的に範囲を広げます。Release はすべての必須検査を新たに実行し、CI 結果を再利用しません。どちらも検証したソースと順序付きゲート ID に証拠を結び付けます。詳細は [CI と Release の証拠](../reference/ci-release-evidence.ja.md) を参照してください。

ソースアーカイブには Cargo のソース、ロックファイル、リポジトリのガイド `.ai/README.md` が含まれます。
`.gitattributes` は `.ai` のその他の内容と生成ディレクトリを除外します。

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
| クリーンソースの独立全対象公開（`source_only_release`） | `source_only_release_branch=true`、`publish_candidate=true`、`source_only_pull_request`、`source_only_ci_run`、予定の `to_tag` を指定し、`release/<to_tag>` から実行します。PR/CI は受け入れ済み main の起点であり、以後のリリース修正の公開証拠ではありません。5 つのネイティブ環境で適用される全ゲートを再実行します。 |
| 公開済み資産の確認と復旧 | `post_release_acceptance` は既存の引き渡し証拠を照合します。再ビルド・再公開なし。`close_only` は以前の成功した証拠を使います。`independent_public_acceptance` は公開済みの組を確認し、公開や Work Item の close は行いません。 |

#### クリーンな公開ソースのリリース

Rule ID: `release.clean-source`

Work Item を伴わない公開に使用します。Work Item、Contract、復旧、run の再利用、対象限定の入力とは併用しません。`from_tag` は直前の安定公開版を指定し、初回と確認できる場合のみ省略します。

1. **受け入れ済み main を起点として固定。** マージ済み PR と成功した開発 CI を使い、そのコミットから `release/vX.Y.Z` を作成します。リリース固有の修正は同じブランチで行います。読み取り専用の事前検査は起点、現在のリモートブランチ、ソースツリー、workflow、manifest、発起者の権限を照合します。
2. **リリースブランチから独立 Release を実行。** 予定の `to_tag` と起点の PR/CI を指定します。Linux x86_64/ARM64、macOS Intel/ARM64、Windows x86_64 の実際のネイティブ runner で、適用対象の登録済みゲートをすべて実行します。環境固有の例外には適用可能な別環境の実行証拠が必要です。欠落・失敗・0 件の実行は成功として扱いません。5 つの台帳を同じソース、計画、run attempt に結び付け、開発 CI の結果は Release の結果として再利用しません。
3. **全検証と成果物の受け入れ後に公開。** 5 台帳の集約、パッケージ、SBOM、チェックサム、staged 導入・更新、attestation を確認し、同一 attempt のタグ作成準備証拠を封印します。その後に初めて不変の注釈付きタグを作成し、公開前に権限とリモートブランチ・タグを再確認します。workflow token でタグを作成できない場合、権限者は準備証拠と候補 SHA を確認したうえで、待機中にその正確な注釈付きタグのみを作成できます。競合タグの強制変更や移動は禁止です。
4. **失敗時はリリースブランチ内で対応。** 修正後の新しい候補 SHA に対して全量 Release を再実行します。開発 CI へ戻さず、別 attempt の証拠を流用しません。公開ダウンロードと受け入れの確認後、検証済み修正を `main` に戻します。タグが既に存在する場合、別の候補に移動しません。

従来の既存タグによるクリーンソース公開経路は廃止しました。一致する不変タグが存在しても、新規のクリーンソース公開は独立リリースブランチが必須です。過去の証跡は読取可能ですが、新規公開の根拠にはできません。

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

push だけでは公開しません。Work Item 経路は欠落した tag、lightweight tag、候補と異なる tag を拒否します。独立クリーンソース経路では最終検証前の未作成タグのみを認め、公開時は正確な注釈付きタグを要求します。失敗タグの移動や再利用は禁止です。

旧プレビューと単一プラットフォームの公開経路は廃止しました。既存の証拠は参照できますが、新規公開は共通の 5 プラットフォーム全量検証を使用します。Work Item 管理の公開は Contract・権限・ソース証拠・公開後の受け入れと close を維持し、`release_preflight` で Contract を検証して各 runner の実行証拠に結び付けます。

#### tag を作る前の候補プリフライト

この節のコマンドは Work Item 管理下の候補用です。独立したクリーンソースでは上記のリリースブランチ経路を使います。

tag は release source を凍結します。workflow は tag の peeled commit を読み、失敗した tag は永久に保持されます。そのため
`git tag -a` の**前**に、候補の事前検証を実行します。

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
重い gate を列挙し（`native_release_quality` では引き続き実行され、ここでは主張しません）、archive commit を与えた場合は finish から
archive への遷移を検証します。さらに `release_preflight` がネイティブ検証前に実行する Contract-aware gate（宣言した scope、レビュー、route）も評価し、宣言範囲外の変更 path があればリリース全体が阻止されます。scope の修正は `work-item amend` でしかできず、checkpoint 後は明示的な人間レビューが必要で、archive 後は不可能です。そのため開始時に Work Item 自身の文書投影を scope に含め、内容をコミットした直後、検証の前にプリフライトを実行します。候補を変更すると verification evidence は失効します。Work Item が active のうちに修復します。
`retry` recovery decision で再度開き（archive 前の `checkpointed` または `finish_ready` のみ）、再検証・再 finish し、プリフライトを
やり直します。archive と tag push の後は source が凍結され、修復後の候補を peel しない tag は予約されたまま残り、次の候補は
patch version を一つ進めます。provider Release のない tag は未公開の予約候補であり、installation baseline ではありません。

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

### macOS 向け Homebrew 受け入れ確認

目標のコマンドは `brew install xinglun/tap/ai-cockpit` です。公開版で確認するまでは利用者向けの案内にコマンドを掲載しません。リリース担当者は、プロジェクトの tap を事前登録していないクリーンな対応 Homebrew で、このコマンドをそのまま実行できるようにします。Apple Silicon と Intel で承認された公開版をインストールし、想定の Formula と承認したバージョンを解決できることを確認します。公開制品、実行環境、インストール記録を保持します。Formula の生成やアップロード、ローカル検証、事前登録済み tap での成功を代用せず、どちらかが未確認なら macOS 手順を合格としません。

この確認は公開後に行います。外部カタログへの収載をソース CI や最初の公開制品の作成条件にはしません。

### Post-release adopter acceptance

publication 前に `staged_adopter_acceptance` は download 済み candidate archive、manifest、
checksums を source `HEAD` に bind し、canonical adopter lifecycle、isolation checks、cleanup
proof を実行します。同じ Linux ランナー内で、アップグレードの分片が直前の public
Release から staged target への移行を検証します。公開には両方の検証完了が必要です。
receipt は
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

publication 前の staged N-1 検証 は public N-1 archive と staged candidate archive を使い、
source build や任意 verification command に置換しません。publication handoff の後は、
`adopter_acceptance` が一つの Linux runner 上でインストールとアップグレードを独立して
実行し、それぞれの証跡を残します。独立した公開版の検証ではアップグレードのみを実行します。
全体公開の `from_tag` は、provider API で確定した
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

公開では成果物のソースと workflow dispatch の識別子を記録します。Work Item 経路や過去の公開後受入では両者が異なる場合があり、高コスト処理前にリモートの peeled tag を確認します。独立ブランチ経路では両者を正確な検証済み候補に結び付け、全受け入れ後に注釈付きタグを作成または照合します。どちらも既存タグを書き換えません。

CLI と MCP の `verify` JSON は `runtimeVersion` と `runtimeDigest` という Runtime identity fact を返します。
公開後の acceptance harness（Core 自体ではありません）が Release evidence を受け入れる前に、公開 download binary の
identity と結び付けます。harness 外で JSON を使う場合の比較責任は caller にあります。

[Linux・Windows 公開パッケージの照合](maintainer-package-verification.ja.md)
