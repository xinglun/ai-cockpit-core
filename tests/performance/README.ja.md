---
author: Ray
title: "パフォーマンス受入れフィクスチャ"
description: "代表的な計測条件の選び方と、診断結果とリリース合否の違いを説明します。"
audience: [contributor, reviewer]
status: current
authority: navigation
verificationGate: docs_acceptance
---

# パフォーマンス受入れフィクスチャ

`cargo test -p cockpit-cli --test performance -- --nocapture` を実行すると、warm
な `status` 起動と中規模リポジトリの observe を測定できます。テスト出力にはサンプル数、
中央値、読取ファイル数、observe 経過時間を記録します。

knowledge crate には 10,000 レコードの無関係な依存関係クエリもあり、
`historical records accessed = 0` を検証します。有界検証 receipt は
`nodesPlanned`、`nodesExecuted`、`nodesReused`、`gitCalls`、`filesRead`、
`filesHashed`、`processesSpawned`、`elapsedMs` を記録します。

<50 ms の status と <100 ms の増分 observe はリリース目標であり、証拠のない主張では
ありません。リリースゲートでは対象プラットフォームの実測出力を evidence bundle に添付します。

Runtime は identity-bound な `PerformanceBaseline` を提供します。`runtimeVersion`、
`runtimeDigest`、`repositoryId`、取得時刻、sample、budget が必須です。
旧 schema 1 fixture では Rust `cockpit-performance-regression-gate` binary と baseline/candidate JSON を使い、sample 欠落、
zero iteration、identity 不一致、budget regression を拒否します。この gate は取得済み evidence だけを読み、
source fallback を build しません。schema 2 の P0 evidence 契約は `cockpit-performance-regression-gate --p0` が個別に検査します。
baseline/candidate の Runtime version/digest は異なっても構いませんが、repository identity、repository snapshot、
evidence の完全性、比較可能な環境を結び付けます。budget は
`warm.p50Ms`、`warm.p95Ms`、`warm.p99Ms` のいずれかを明示し、不十分な percentile は gate failure とし、
`elapsedMs` や別 percentile への fallback は行いません。

schema 2 の release-grade 収集と比較では、budget が使う各 percentile（`p50`、`p95`、`p99`）に少なくとも
100 個の有効な warm sample が必要です。少数 sample は `cockpit_verification::benchmark_stats::summarize` で診断できますが、
P0 gate を満たす証拠にはなりません。
`cockpit-paired-performance-report` は scenario ごとに raw warm sample を比較し、p50/p95/p99 の差分と明示された noise budget を出力します。identity または budget が取得できない場合は `unknown` とし、欠測を zero や改善として扱いません。
`cargo run --locked -p cockpit-verification --bin cockpit-paired-performance-report -- --baseline BASELINE.json --candidate CANDIDATE.json --output REPORT.json` で実行します。

`cargo run --locked -p cockpit-verification --bin cockpit-runtime-benchmark -- --summarize status '[120,20,22,21]'` で集計結果を確認できます。有効な warm sample を指定するには 2 個目の JSON 配列を渡します。Rust API は `cockpit_verification::benchmark_stats::summarize(name, raw, valid_warm, release_grade)` です。診断用 p50・p95・p99 の下限はそれぞれ 5・20・100 件です。ファイルシステムの識別には Linux で GNU stat、macOS で BSD stat と diskutil を使います。

`cargo run --locked -p cockpit-verification --bin cockpit-coordination-cost -- --repo REPO --binary RUNTIME` で読み取り専用の調整検査を 3 回記録します。引数または `AI_COCKPIT_BIN` で Runtime を指定しない場合、各サンプルは `unavailable` になります。

`cargo run --locked -p cockpit-verification --bin cockpit-concurrent-verification-benchmark -- RUNTIME REPO OUTPUT [ROUNDS] [CONCURRENCY]`

並行ベンチマークは、短時間実行、別コマンド、失敗、キャンセル、低速実行を同じ Rust バイナリのワークロードで再現します。検証プロセスの起動、タイムアウト処理、レポート出力もこのバイナリが担当します。比較する実行ではワークロードのコマンド識別子をそろえてください。

Verification scheduler は command ごとの resource weight と明示的な resource budget に対応します。
weight が zero または budget 超過なら fail-closed になり、dependency order、protected node、
receipt reuse の意味は変わりません。Repository context と Runtime session は request-scoped であり、
process-level の current repository は作りません。

status と observe の最適化は現在のリクエストと識別情報に限定されます。グローバルな
リポジトリキャッシュや参照元のインストール手順は導入しません。

Portable `cockpit-runtime-benchmark <binary> <repo> <output.json> [iterations]
[work-item-id] [budgets.json]` は schema 2 の end-to-end process wall-clock evidence を出力します。取得順を
保持し、最初に測定した独立 CLI process、OS cache warmup 後の独立 CLI process、常駐 MCP の未測定を明示的に
区別します。各 record は raw sample、warmup 数、sample 数、quantile method、Runtime/repository identity、
repository state、data scale、scenario matrix、phase boundary、cache invalidation reason、resource metric を
保持します。解決された `rustc`、`cargo`、active rustup toolchain の identity も保存し、baseline/candidate の paired 比較は toolchain が一致しない場合に拒否します。Runtime または platform から信頼できる値を得られない read bytes、hash bytes、Git call 数、
child process 数、peak memory は unavailable と記録し、zero にはしません。外部の executable regular file
だけを受け付け、Runtime identity と file SHA-256 を記録して atomic に出力し、source fallback の build/run は
行いません。1 iteration の sanity run から p95/p99 を主張してはなりません。release gate には明示的にレビュー
した budget file と `cockpit-performance-regression-gate --p0` を使用します。旧 schema 1 fixture では Rust `cockpit-performance-regression-gate` を使います。

P0 の scenario matrix は、小規模/大量ファイルの clean repository、単一/複数/大規模ファイル変更、大量の
historical Work Item、複数 concurrent validation request、常駐 MCP の repeat query、無効/古い evidence を含みます。1 回の invocation
は指定された repository に束縛され、未選択の scenario は `not_measured` と記録し、結果を合成しません。
取得した事実が形状を証明できる場合だけ measured とします。`small-clean` は clean かつ tracked file 100 件以下、
`many-files-clean` は clean かつ 1,000 件以上、`single-file-change`/`multi-file-change` は変更 path が
1 件/2 件以上、`large-file-change` は 1 MiB 以上の変更 file、`many-historical-wi` は archived Work Item
100 件以上を要求します。Portable harness は concurrent request や常駐 MCP transport を実行しないため、これらは
明示的に `not_measured` のままです。`invalid-evidence` は evidence path の変更を確認できた場合だけ measured とし、freshness の判断を capture に明示します。
Work Item id を渡すと、同じ 100 warm sample batch で machine-readable Work Item status、
Outcome、verification planning も別 operation として測定します。これらは独立した sample
であり、実行や reuse の測定を置き換えません。Contract→reviewable、verification→finish、
merge 後 cleanup の cycle cost は別 report とし、provider step が取得できない場合は理由を明示します。
Rust コマンド `cargo run --locked -p cockpit-verification --bin cockpit-development-cycle-cost -- INPUT.json OUTPUT.json` は lifecycle capture を別々に処理し、Contract→reviewable、verification→finish、merge 後 cleanup の raw sample、p50/p95、agent operation 数、preflight reject 数を分けて出力します。provider stage がない場合は unavailable とし、0 には置き換えません。
`AI_COCKPIT_BENCHMARK_DIAGNOSTICS=on` と `AI_COCKPIT_BENCHMARK_CAPTURE_DIAGNOSIS=1` を設定すると、各測定 sample に read-only Runtime diagnosis を結び付けます。diagnosis は順次実行される別 CLI 境界であり、その時間も保持します。条件を揃えた on/off capture で overhead を測定します。Runtime が提供しない counter は明示的な unavailable reason を持ちます。
各 fixture/scenario について schema 2 capture を作成し、paired report に渡してください。1 回の invocation が未選択 scenario を暗黙に代替することはありません。

Linux と macOS の直列 CLI 測定では、回収した対象子プロセスに対してカーネルが報告した最大常駐メモリをバイト単位で記録できます。回収済みの子孫の最大値を含む場合があり、プロセスツリー全体の同時最大値ではありません。他の環境や根拠を確認できない測定では取得不可です。この値は診断用であり、承認済みメモリ閾値ではありません。
