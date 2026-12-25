---
author: Ray
title: Governance profile と cost の分離
description: Profile intensity、verification strength、assurance、operation-specific escalation を分離する境界。
audience:
  - contributor
  - maintainer
  - adopter
status: current
authority: canonical
verificationGate: docs_acceptance
---

# Governance profile と cost の分離

開発 CI の影響計画は実行する検査を決めます。保証やコストの目標を示すものではありません。Release は独立して必須検査をすべて再実行します。詳細は [CI と Release の証拠](ci-release-evidence.ja.md) を参照してください。

次の次元を分けます。

- `VerificationTier`（`T0`–`T3`）は verification strength。
- `EvidenceAssurance`（`SelfDeclared`、`RepositoryVerified`、`ProviderVerified`、`EnterpriseVerified`）は evidence provenance。
- Cost observation は measured work の advisory fact だけです。

検証の強さと証拠の出所に関する要件は、ポリシーまたは保護されたゲートが定めます。プロバイダー検証済みの証拠が必要なとき、ローカル実行は代用できません。所要時間やキャッシュで証拠要件を下げたり、権限を得たりすることはできません。対象リポジトリごとに文脈を保持します。
