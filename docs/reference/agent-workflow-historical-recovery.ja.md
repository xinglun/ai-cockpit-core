---
author: Ray
title: "履歴 Work Item の復旧"
description: "過去の Work Item の証拠を検証し、元の記録を書き換えずに復旧経路を選ぶ。"
audience:
  - adopter
  - contributor
  - maintainer
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
---

# 履歴 Work Item の復旧

[ワークフローと経路](agent-workflow.ja.md) · [English](agent-workflow-historical-recovery.md) · [简体中文](agent-workflow-historical-recovery.zh-CN.md)

- active Work Item に完全な typed schema-v2 verification evidence があり、それが旧 Runtime
  で生成された場合は、明示的な `ai-cockpit archive-historical --repo <repository> --id <work-item>`
  compatibility command を使います。旧 receipt と repository、Contract、source の binding
  だけを検証し、source verification の再実行や evidence bytes の書き換えは行いません。
  通常の `archive` は current Runtime に bind されたままで、finalization と close も必要です。

- review receipt は append-only です。Contract または repository snapshot が変わった場合、新しい receipt は digest suffix の decision path に保存され、以前の receipt は historical evidence として残り上書きされません。`work-item recover` は predecessor の Contract/Summary/Outcome/event digest と current Runtime に bind した strict な `retry`、`successor`、または `supersede` decision を記録します。`supersede` には bind 済み successor が必要で、predecessor を明示的な履歴終端状態として archive し、元の bytes を保持します。これは verification を自動で green にせず、predecessor を書き換えません。superseded は現在の成功・失敗ではなく、後続処理は successor が担います。

- review 済みの governance 修正により archived Contract を正当に変更した場合は、歴史 evidence を編集したり古い Contract digest で通常の `work-item recover` を再利用したりせず、`work-item revalidate-archived` を使用します。この command は現在の archive manifest/Contract と完全な historical verification evidence を bind した append-only の `contract_amendment_revalidation` successor decision を記録し、predecessor が pending close の間に `not_ready` successor を作成します。新しい intent、scope、verification、finalization、human close は successor が担当し、repository-bound な terminal evidence が揃ったときだけ predecessor の履歴 close を許可します。歴史が欠落または矛盾する場合は fail-closed のままで、predecessor bytes は書き換えません。

- すでに選択された recovery に複数段の successor が含まれる場合は、完全な lineage が揃ってから `work-item recover-selected-successor-lineage` を一度だけ使用します。これは append-only aggregate receipt であり、隣接する各 edge と各 archived node の正確な Contract、Summary、Outcome、Events、verification、archive、close、finalization、provider PR、human-decision evidence を bind しなければなりません。有効な aggregate は対象 node の pending close projection だけを進め、別の successor を作成せず、不完全な履歴を昇格せず、歴史 bytes を置き換えません。missing、stale、foreign、malformed、fork、ambiguous な member は引き続き fail-closed です。
