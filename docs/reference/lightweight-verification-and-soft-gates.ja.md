---
author: Ray
title: "軽量検証とソフトゲート"
description: "必須のガバナンス制御を弱めず、証拠に基づき検証強度を比例配分する。"
audience: [adopter, maintainer, reviewer]
status: current
authority: canonical
verificationGate: docs_acceptance
---

# 軽量検証とソフトゲート

[English](lightweight-verification-and-soft-gates.md) · [简体中文](lightweight-verification-and-soft-gates.zh-CN.md)

開発 CI が検査を省略できるのは、候補の影響範囲を確認できた場合だけです。未実行は合格ではありません。検証済みの差分で影響を特定できなければ、保守的なフォールバックを使います。詳細は [CI と Release の証拠](ci-release-evidence.ja.md) を参照してください。

警告は読者に注意点と次の行動を示します。必須検査の代わりにも作業の承認にもなりません。必須検査の失敗には、修正またはその境界で明示的に認められた判断が必要です。開発 CI が通っていても、Release は必須検査を全件再実行します。

対象リポジトリごとに、その Work Item、Contract、リポジトリの文脈を使います。別リポジトリの結果を証拠として流用できません。結果の読み方は [検証の意味](verification-semantics.ja.md) を参照してください。
