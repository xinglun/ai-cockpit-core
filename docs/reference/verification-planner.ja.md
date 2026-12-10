---
author: AI Cockpit maintainers
title: Policy 駆動 Verification Planner
description: Policy と Stage から追跡可能な Verification plan を作る境界を説明します。
audience:
  - adopter
  - contributor
  - maintainer
status: implemented
authority: canonical
lastVerifiedBy: documentation-acceptance
---

# Policy 駆動 Verification Planner

Planner は Organization、Project、Work Item の Policy layer をこの順序で
消費します。Policy rule は独立した `requiredTier` と `requiredAssurance`
を持つ `VerificationRequirement` を指定できます。`T3` は強い
Verification が必要であることだけを示し、ProviderVerified や
EnterpriseVerified を意味しません。

選択した operation と stage について、Planner は次を要求します。

- 入力された各 Policy layer に一致する rule があること
- requirement が有効で、source policy id を参照すること
- stage reference が要求された stage と一致すること
- protected gate を要求する場合、対応する gate reference があること

rule または reference が不足する場合は fail-closed です。下位 Policy は
evidence や tier/assurance を強化できますが、上位要求を弱められません。
Planner 出力には source policy id と escalation reason が記録されるため、
required tier が operation 名の隠れたルールになることはありません。

Planner は Verification requirement だけを定義し、人間の権限、provider
assurance、依存関係の完全性、実行再利用、性能免除は作りません。

checkpoint 済みで現在の preflight が red ではなく、Contract と repository
snapshot の identity が一致する active Work Item では、Summary に typed
required check がまだ無い場合でも、Runtime は Contract に宣言された check
を一度だけ実行できます。これは初回検証の実行境界であり、passed evidence
ではありません。`finish`、`archive`、`close` は引き続き正式な
identity-bound receipt を要求します。failed、重複、stale、foreign、malformed
な entry は、project process の spawn 前に引き続き fail-closed です。

Archive 済みの approach artifact は archive manifest に束縛されます。現在の Work Item 状態を示すのは active artifact です。

## ソースコードカバレッジ

カバレッジは実行されたコードを示しますが、期待する結果をテストが検証したことまでは
示しません。Core の Cargo エイリアスで行・領域カバレッジを任意に計測できます。[任意ツールの導入手順](../../CONTRIBUTING.md#optional-source-coverage)を参照してください。
通常のテストやリリースでは導入・計測しません。

```text
cargo coverage -p cockpit-core --show-missing-lines
cargo coverage -p cockpit-core --json --output-path target/source-coverage.json
```

ワークスペース全体の基準値が必要な場合は `-p cockpit-core` を `--workspace` に
置き換えます。同じ対象、機能フラグ、対象範囲、テスト選択の結果だけを比較します。
部分計測は全体または 5 プラットフォームの結果ではありません。安定版の計測では分岐や
doctest は対象外です。現在のソースの成功した計測だけを使用し、失敗後に残る古い
レポートは再利用しません。レポートは `target/` に
出力し、ソース配布物に含めません。

カバレッジの計測と Outcome への表示は Core 専用です。対象リポジトリのツールの
探索、レポートの取得、しきい値の追加は行いません。既存の CI と必須チェックは
変更しません。

変更の影響を受けるシナリオと期待結果を Contract に記録し、重要な未実行分岐には動作の
アサーションを追加します。カバレッジは Gate・Verus・既存のリリース検証を置き換えません。
日常は影響範囲でテストを選び、リリースは引き続き全量検証します。

Core の保守担当者は、信頼済みチェックアウトの絶対パスをローカル検証環境の
`AI_COCKPIT_CORE_COVERAGE_ROOT` に一度設定できます。ホスト CI とリリースは
対象外です。ローカル CLI は、承認済みのパッケージ全体の検証が実際に成功した
場合のみ、その検証に含まれ、影響を受ける crate を計測します。計測は独立した
一時ビルドで最大 90 秒、既存の判定には影響しません。Outcome は変更ファイルの
未実行箇所と必須チェックとの関連が宣言されていない Contract シナリオを示します。
どちらもシナリオ失敗の証拠ではありません。古い計測は現在の結果として使わず、
凍結された要約を既存のアーカイブ Outcome 配信に載せます。
