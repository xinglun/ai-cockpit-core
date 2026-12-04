---
author: AI Cockpit maintainers
title: "パフォーマンス測定とベースラインの状況"
description: "現在の Runtime の測定方法と、ローカル結果をリリース証跡から区別する基準。"
audience:
  - maintainer
  - reviewer
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
---

# パフォーマンス測定とベースラインの状況

このクリーンなソースには、現在の候補で実測したベースラインは含まれていません。
性能目標はここでは未検証です。ビルドやテストの成功は、パフォーマンス測定の代わりにはなりません。

## 現在の候補を測定する

ローカルの status とリポジトリ観測のテストを実行します。

```sh
cargo test --locked -p cockpit-cli --test performance -- --nocapture
```

プロセス全体の所要時間を測定するには、`RUNTIME_BIN` に対象の実行ファイル、
`FIXTURE_REPO` にローカルのベンチマーク用リポジトリ、`REPORT_JSON` に出力先を指定して実行します。

```sh
cargo run --locked -p cockpit-verification --bin cockpit-runtime-benchmark -- "$RUNTIME_BIN" "$FIXTURE_REPO" "$REPORT_JSON"
```

テスト用データ、コールド・ウォーム測定、ペア比較、開発サイクルの個別レポートは
[パフォーマンス受け入れ](../../tests/performance/README.ja.md)を参照してください。
生のサンプルを保存し、候補と実行ファイルの識別情報、ソースの状態、ホスト、ツールチェーン、測定設定を記録します。
測定できない段階は、その旨を明記し、ゼロに置き換えません。

## 結果を解釈する

ウォーム状態の status が 50 ms 未満、キャッシュがヒットした増分観測が 100 ms 未満という数値は、
性能目標であり、実測結果ではありません。キャッシュのない最初の観測は別に測定します。
ローカルの結果は記録された環境に限られ、リリース受け入れ手順に従って不変のリリース候補を測定した証跡の代わりにはなりません。
