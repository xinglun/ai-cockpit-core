---
author: Ray
title: Test architecture
description: Rust project の layered、negative-first verification と quality gate の責任境界。
audience:
  - contributor
  - maintainer
  - reviewer
status: current
authority: translation
canonical: docs/reference/test-architecture.md
verificationGate: docs_acceptance
capabilityClaims:
  - layered_verification
---

# Test architecture

[English](test-architecture.md) · [简体中文](test-architecture.zh-CN.md) · [日本語](test-architecture.ja.md)

Verification は layered かつ negative-first です。repository に明示的な evidence がある場合だけ layer を verified とし、利用できない layer は `not_applicable` または `unknown` として記録します。暗黙に green にはしません。

| Layer | Rust evidence boundary |
| --- | --- |
| Protocol/schema/state machine | `cargo test --workspace`、typed protocol test、lifecycle/property regression |
| Repository transaction / lifecycle | attach、Contract、checkpoint、verify、finish、archive、close、recovery、isolation の repository/CLI integration test |
| Verification executor | bounded argv 実行、worker 制限、reuse identity、failure retention、scope test |
| Security/adversarial | conformance と absurd-case fixture、path/symlink/identity tamper、prompt-injection と weakening regression |
| Hosted platform | GitHub Actions Windows/runtime と V1 semantic oracle。provider state は external evidence のままです。 |
| Release/adopter | immutable public archive、checksum/SBOM/provenance、fresh adopter と N-1 upgrade harness |
| Documentation/governance | tri-language metadata、parity、inventory、status-promotion、governance-integrity check |

開発 CI は実際の Git 差分と登録済みの依存関係から検査を選びます。未実行は合格の証拠になりません。Release は必須計画の全項目を新たに実行します。詳細は [CI と Release の証拠](ci-release-evidence.ja.md) を参照してください。

Local check が証明するのは repository fact だけです。provider approval、enterprise identity、全 external consumer compatibility、universal test coverage は証明しません。`target/` の report と generated receipt は evidence output であり、手編集してはいけません。

Git フィルターの設定を認めないリポジトリの検証では、システムとグローバルの Git 設定を読まない子プロセスで対象のテストだけを一度実行します。共有プロセスの環境を変更せずに Git LFS の設定を切り離せます。

公開が中断した場合、公開開始時の記録と復旧結果を照合します。直前の検証でプロセス情報がすでに Summary に書き込まれています。検証前のスナップショットとの差分を認めるのは Summary の `processCleanup` と `updatedAt` だけです。他の記録はバイト単位で一致する必要があります。

証拠の読み戻しは観測に限り、復旧、アプリによる書き込み、公開、承認を起動しません。MCP は読み取り要求一件の直後に EOF を受け取り、書式と末尾の改行を含む元のバイト列からダイジェストを計算します。メモリ上の `ordinary_receipt_readback` は `attempt_id` と `receipt_digest` だけを比較します。合成フィクスチャ `ordinary_rule_readback_observation` は受領記録の形式に依存せず、先頭コミット、ルール、エンドポイント、リポジトリ、参照の五つだけを比較します。どちらもジャーナルを開かず、変更を送信しません。`ordinary_verification_file_reopen` ではダイジェストだけを残す公開で `receipt` キーを省きます。ゲート台帳の読み取りは受け入れや廃止を決定しません。

ブランチのテストでは、`agent` 上のチェックポイント済み作業項目は `notes.txt` のみを対象とし、開発ベースは `rules` を公開します。受け付け時に操作がプロジェクトでサポートされているか確認します。公開の承認は該当する要求とコミットに限ります。再試行は承認にならず、別の要求への決定は流用できません。作業項目は独自にルールを解除したり弱めたりできません。容量テストでは合成の所有者が保留中の要求を承認した後、同じルールを変更せず再提出します。ルール保持テストで保護を強める場合は決定が不要です。

macOS では、ビルド直後のプロバイダースタブの初回起動が観測時間の上限を超えることがあります。フィクスチャは観測前に引数なしで一度実行し、終了コード 3 を確認します。

アーカイブのテストでは、展開せずにエクスポート内容と固定したツリーを照合します。ルートでのエクスポート除外は文書の編集責任を決めません。大きなツリーでも両方のパイプのデータ量を抑えるため、リクエストは一件ずつ送ります。

構成の検査で Git を読む時間には上限があります。ホストの負荷が高いと、対象の規則を評価する前に時間切れになることがあります。フィクスチャはこの時間制限による拒否だけを最大 4 回再試行します。
