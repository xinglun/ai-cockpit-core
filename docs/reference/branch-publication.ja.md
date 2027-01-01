---
author: Ray
title: Work Item ブランチの公開
description: 管理されたブランチ公開の入口が確認する内容と、制御できない範囲。
audience: [maintainer]
status: current
authority: translation
canonical: docs/reference/branch-publication.md
verificationGate: docs_acceptance
---

# Work Item ブランチの公開

**現在のソースの範囲。** 以下はリポジトリ内の実装の説明であり、インストール済みのリリースや接続中のツールが対応していることを意味しません。

`ai-cockpit work-item publish-branch --repo <checkout> --id <work-item>` は、コミット済みの現在のブランチを一度だけ push します。MCP ツール `work_item_publish_branch` も同じ動作で、`apply=true` が必要です。

## push の時点で確認すること

- Work Item が通常（委任ではない）かつ進行中で、Contract が承認され checkpoint 済みであり、判断待ちのルール変更がないこと。
- 現在のブランチが開発ベースではなく、merge base 以降に変更した全パスが Contract の範囲内であること。
- 開発ベースにある現行のプロジェクトルールが、設定された送信先への公開を許可していること。開発ベースにルールファイルが一度もなかったリポジトリでは制限は追加されません。以前あったファイルがなくなっている場合は送信しません。ルールを無効にするには、承認を経て空のルールファイルを提出してください。この入口には記録済みの開発ベースが必要です。初回設定では候補が複数あれば尋ねます。それ以外は `attach --development-base <remote>:<branch>` で設定します。リモートはローカルパスか正規の SSH である必要があり、この入口は HTTPS に対応していません。浅い履歴で判断できない場合も送信しません。リモート履歴の書き換えや、開発ベースやリモートの切り替えは検出できません。
- 送信直前にコミット、ルール、送信先を再確認します。push は lease で保護した fast-forward で、送信先はローカルまたは正規の SSH リモートです。リポジトリの hook と設定は使いません。

結果は `refused`（未送信）、`awaiting_approval`、`published`、`unconfirmed` のいずれかです。 提供する入口には同期セッションがなく、通常の Contract は管理下のブランチ公開と同じ現行ルールで審査します。Contract を変更したら事前確認とチェックポイントをやり直します。送信結果が未確認なら、再送せずにリモートを読み戻します。コマンドを再実行すると、先端が異なり検査に通った場合は送信する可能性があります。

送信前に、公開しようとする内容を `.ai/evidence/publications/` に記録します。記録できない場合は送信しません。各試行の結果は後から追記し、`ai-cockpit audit query` で試行と記録済みの判断を一覧できます。結果のない試行は、リモートに届いた可能性も届いていない可能性もあります。これらはローカルの記録であり、リモートが発行した証明ではありません。

## ルールがレビューを要求する場合

Agent は停止して、責任者に要求内容を示します。責任者は `work-item branch-publication-decision` に `--request`、`--human-decision approve_branch_publication` または `reject_branch_publication`、`--actor`、`--authority-source`、`--reason` を指定して判断を記録します。MCP からは記録できません。判断はコミット、送信先、ルールの一組だけに有効で、新しいコミットには改めて必要です。

## 保証レベル

確認はこの入口を通る push にだけ適用されます。Git の認証情報を持つ者は Agent を含め、直接 push することも判断を記録することもできます。そのため報告には `otherRemoteAccess:not_controlled`、`approval:self_declared`、`independentApprovalVerified:false` と記載します。リモート側の制限はホスティングサービスの役割です。

## 公開を成果物として宣言する

`--deliverable project_operation:publish_branch` で開始する Work Item は、プロジェクトの capability 宣言にその操作が必要です。その Contract はこの入口が適用するのと同じ現在のルールで審査されます。拒否ルールがあれば開始と preflight の時点で拒否し、レビュー要求は後で正確な commit に対して判断します。
