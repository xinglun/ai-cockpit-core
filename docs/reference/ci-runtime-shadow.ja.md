---
author: AI Cockpit maintainers
title: CI Runtime verification shadow
description: 型付き repository quality route と route build Runtime execution shadow。
audience:
  - adopter
  - contributor
  - maintainer
status: implemented
authority: canonical
lastVerifiedBy: documentation-acceptance
---

# CI Runtime verification shadow

> shadow が必要な場合、同じルートジョブでビルドした Runtime と SHA-256 を使用します。

`ai-cockpit gate-plan` は changed
paths、Contract risk、workflow stage から `light`、`standard`、`strict` を選択します。
unknown path、release-owned path、high risk、merge、release stage は `strict` へ
escalate します。型付き route receipt は Git base/head、changed paths、Contract の
path/digest、manifest byte digest、選択理由、順序付き gate ID を bind します。
ゲートランナーは現在の repository facts で receipt を検証し、canonical manifest で
選択されたゲートだけを実行します。Linux の pull request と push では Rust ランナーを
使用します。Contract に紐づくルートには、検証済みの Contract ゲートレポートが必要です。
リリースとタグの復旧でも、選択したソースが現在のゲート manifest を持つ場合は同じ
ランナーを使用します。

CI は、選択されたプロファイルが `standard` または `strict` で、ルートに Contract が
ある場合に限り、shadow を実行して結果をアップロードします。外部リソースに紐づかない
アーカイブ済み PR は shadow を行わず、通常のリポジトリゲートを実行します。外部リソースに
紐づくアーカイブ済み PR は、読み取り専用の Contract チェックで、対応するアーカイブ済み
Contract、アーカイブマニフェスト、識別情報、適用範囲を検証します。不一致の場合は失敗し、
Contract のない通常ルートには切り替えません。ホスト側の Work Item 検証は別の処理で、
active ルートで信頼できる呼び出し元の初期化に成功した場合に限り実行します。

profile は累積です。`light` は docs と governance-policy regression、`standard` は
Cargo fmt/Clippy/package gates、route build Runtime shadow、source conformance を追加し、
`strict` は release、workflow、performance、adopter、source-archive gates を追加します。
Pull request は path/risk route を使用し、merge push の stage floor は strict です。
release source quality は常に `strict` を明示要求し、route receipt と gate report を
upload します。

ルートジョブは共有プランナーをビルドして、型付きルートレシートを一つ生成します。
品質ジョブは shadow の前に同じレシートをソースの head と実際にテストする Git リビジョンに
紐づけます。ゲートランナーは同じレシートを検証し、選択されたゲートを一度ずつ実行します。
別の `ci_runtime_shadow_regression` ゲートは実行スクリプトのポリシーを検査し、ホスト側の
CI では SHA-256 を検証した共有のビルド済み Rust チェッカーを使います。

PR 段階では、クローズ済み Work Item の文書反映と状態整合性はマージ後に同期された記録を
必要とします。ゲートランナーは両方を `not_applicable`、理由を
`deferred_until_synchronized_main` と記録します。延期は合格を意味せず、ほかのゲートは
実行されます。light 以外ではワークスペースのパッケージテストのカバレッジが必須で、
通常ファイルのレシートがある場合にだけアップロードします。`light` では不要です。

shadow が必要な場合、同じルートジョブの Runtime を SHA-256 で検証し、
ワークスペースのバージョンと照合してから、
`verify --command git --args version` を実行します。標準プロファイルは
選択された品質ゲートで一度だけ実行します。ビルド証拠の欠落、実行ファイルや摘要の
不一致、および確認に失敗した出力は拒否します。

これは repository CI/release layer の policy です。Runtime-global T0–T3 route、
affected-graph completeness、cross-Work-Item physical execution、generic CLI
`verify --command` semantics は主張しません。shadow は execution identity
check であり、選択された manifest gates や provider/enterprise assurance の代替では
ありません。
