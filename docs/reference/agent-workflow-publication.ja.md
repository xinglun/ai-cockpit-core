---
author: AI Cockpit maintainers
title: "Agent のソース公開"
description: "Agent のソース公開"
audience:
  - adopter
  - contributor
  - maintainer
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
---

# Agent のソース公開

[元の手順と経路](agent-workflow.ja.md) · [English](agent-workflow-publication.md) · [简体中文](agent-workflow-publication.zh-CN.md)

## クリーンな公開ソースのリリース

公開ソースに非公開の作業項目や証跡をコミットせず、ソース専用リリース経路を使います。通常の PR CI の成功とマージ後に、ソースコミット、マージ済み PR、通常 CI の実行 ID、予定タグを指定して読み取り専用の事前確認を実行します。前回の正式タグは、GitHub で初回公開だと確認できた場合にだけ省略できます。このローカルの読み取り専用事前確認では、ソース、バージョン、正式対象、タグの衝突、型付き計画を確認します。パッケージの作成、タグの作成、公開権限の付与は行いません。[ホスト上のワークフロー](../../.github/workflows/release.yml)で `publish_candidate` の代わりに `source_only_preview=true` を選ぶと、ソースを検証し、全 5 対象のパッケージと SBOM を生成します。パッケージはワークフロー実行の成果物としてアップロードされ、公開 Release の配布物にはなりません。このモードではリリースの取りまとめと公開を行いません。

事前確認の成功後、権限を持つメンテナーまたは管理者が不変の注釈付きタグを作り、デフォルトブランチから `publish_candidate=true`、`source_only_pull_request`、`source_only_ci_run` で正式ワークフローを起動します。実際のタグ、起動者の権限、CI、チェックアウトしたソースは実行時に再確認します。厳格な品質ゲート、五対象のビルド、SBOM、ハッシュ、インストール、公開後受入は変わりません。非公開の作業項目はこの経路ではクローズしません。

## Work Item 管理経路のリリースタグ順序

PR の merge と有効な pre-merge finalization receipt の commit が完了してから Release
tag を作成します。Source quality は、不変の tag 上で receipt が identity-bound であり、
receipt に記録された PR head が tag commit の ancestor であることを Git が証明できる
場合に限り、`awaiting_merge_close` 境界として扱います。これは Work Item の close や
cleanup の免除ではありません。公開後の binary で `finalize`、`finalize-verify`、構造化
human `close` を続けて実行します。通常 branch、証明できない tag、malformed receipt は
引き続き fail-closed です。

- `finalize-plan` は正確な Work Item branch/worktree、provider PR、merge head、
  remote、束縛された target branch、cleanup 計画を記録します。branch や worktree を削除しません。
- `finalize` は PR、head、dirty state、protection の確認が通った後だけ、正確な
  merge 済み branch/worktree を処理します。branch の silent deletionは禁止です。
- `finalize-verify` は identity-bound finalization receipt と repository-local
  postcondition を検証します。provider-side state は delegated evidence に基づき、Runtime
  が provider を直接照会するわけではありません。同期済みの束縛された target branch と clean worktree
  の readiness は別に確認します。provider error、identity mismatch、観測不完全は `unknown`
  として Work Item を recovery のため open に保ち、続行の許可にはしません。
- `retain` は owner、理由、scope、期限または review 条件を持つ明示的な Human
  Decision です。保持した resource を cleanup 成功に黙って変換せず、新しい `close` を
  認可しません。旧い close 済み record だけが上記の限定的な deleted reconciliation を
  受けられます。
- `finalize-verify` が `Deleted` で成功する前に `close` してはいけません。失敗時は retry
  identity と可視の yellow/red Outcome を保持します。
