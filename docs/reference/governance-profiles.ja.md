---
author: Ray
title: Governance Profile
description: Work Item のチェックポイント方針と、検証・証拠・権限の境界。
audience:
  - adopter
  - maintainer
  - reviewer
status: current
authority: translation
canonical: docs/reference/governance-profiles.md
verificationGate: docs_acceptance
---

# Governance Profile

[English](governance-profiles.md) · [简体中文](governance-profiles.zh-CN.md) · [日本語](governance-profiles.ja.md)

Work Item では、どの段階でチェックポイント検証が必要か、どの検査を含めるかを指定できます。`checkpointPolicy` の値は [Contract フィールド](contract-fields.ja.md) を参照してください。これは Work Item の設定であり、開発 CI の段階を選んだり、Release を開始したりするものではありません。

## 検証、証拠、権限

- `VerificationTier` は必要な検証の強さ、`EvidenceAssurance` は証拠を誰が何で裏付けたかを表します。どちらも merge、公開、スコープ変更の権限を与えません。
- 開発 CI は影響範囲から検査を選びます。Release は必須検査を全件実行して新しい証拠を得ます。詳細は [CI と Release の証拠](ci-release-evidence.ja.md) を参照してください。
- 実行時の判定は宣言された影響情報を利用します。すべての呼び出し元や外部利用者を推定するわけではありません。削除、名前変更、廃止で証拠が必要なら、Contract に追加し、確認できないときは不明としてレビューに回します。[参照実装との比較](reference-parity.ja.md) を参照してください。

人の判断が必要なタイミングは [Cockpit のステータスの読み方](how-to-read-cockpit-status.ja.md) を参照してください。
