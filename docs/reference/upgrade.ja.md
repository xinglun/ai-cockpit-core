---
author: Ray
title: Upgrade
description: shared Runtime と repository attachment を更新する境界。project readiness とは別です。
audience:
  - adopter
  - maintainer
status: current
authority: translation
canonical: docs/reference/upgrade.md
verificationGate: docs_acceptance
capabilityClaims:
  - runtime_upgrade
---

# Upgrade

[English](upgrade.md) · [简体中文](upgrade.zh-CN.md) · [日本語](upgrade.ja.md)

Installed Runtime の upgrade と repository schema migration は別の操作です。Runtime-only upgrade は通常、マシンの shared binary だけを変更し、repository の `.ai/` bytes は変更しません。Migration は plan、backup/rollback evidence、human decision を伴う明示的な reviewed repository Work Item です。

## Runtime upgrade

Rule ID: `runtime.upgrade`

旧 Runtime を残すのは、必要に応じて検証済みの旧バイナリーを運用者が選んで戻すためです。repository migration の復旧は、別途レビューしたバックアップと復旧計画に従う場合に限ります。自動 rollback や、あらゆる upgrade 失敗からの一律の復旧は保証しません。

インストール前に immutable public Release archive を使い、manifest、SHA-256、runtime identity を検証します。新 binary が doctor と release acceptance を通るまで、rollback 用に現在の Runtime を残します。インストール後も各 repository には明示的な attach と request-scoped command が必要です。

```sh
ai-cockpit inspect --repo /path/to/project
ai-cockpit compatibility --repo /path/to/project
ai-cockpit doctor --repo /path/to/project
```

Runtime は commit、push、PR の open/merge、global Agent/MCP configuration の編集を行いません。managed adapter を変更する場合は target repository の別の明示的な `agent install` Work Item とします。

repository migration や managed-file replacement の前に、active Work Item を意図せず変更しない
ことを確認します。Migration plan には対象 path、schema/version transition、backup location、
rollback condition、human decision を明記します。plan が欠落、malformed、conflict、stale の
場合は write を停止します。Runtime upgrade だけで新しい project profile を有効化したり、
repository を ready と判断したりはしません。

project-owned または diverged な governance file を検出した場合は現在の bytes を保持し、
review 用の conflict report を出します。ファイルの上書きや generated evidence の手編集は禁止です。
Cursor rule を含む managed Agent adapter は ownership と detach を持つ明示的な repository-local
install であり、Runtime upgrade が暗黙に注入するものではありません。

repository migration は保守作業として、active Work Item を終了し、この checkout の新旧 Runtime、CLI、MCP を停止してから行います。linked worktree や確認できない active 状態では書き込みません。`MIGRATION_PENDING` の場合は意図記録と関連ファイルを保全し、`compatibility` で読み取り専用の確認だけを行います。既に承認された正確なトランザクションは、次回の attach、start または migrate apply 時に現行 Runtime が新たな承認なしで完了を試みます。外部の変更や未対応の意図は上書きしません。一般的なロールバックはありません。

CLI の `status`・`observe` と、すでに接続している MCP の対応するツールは同じ保留状態を
返すだけで、処理を再開しません。保留中の checkout には新しい MCP サーバーは起動しません。
新しい Runtime の `attach` または `migrate apply` で記録済みの移行を整合させてから MCP に
再接続します。`start` は、成果物の受付条件を満たした後にのみ移行を再開できます。

同一 schema の Runtime 更新では、設定・ルール・既存 Work Item を変更しません。実行中の処理を終了してから長時間稼働する MCP セッションを再起動または再接続してください。既存セッションは起動時の Runtime identity を保持します。書き込み前に `compatibility` で新しい版とバイナリ digest を確認し、MCP は再接続後の `initialize` 応答の `serverInfo` と照合します。検証証跡が古い場合は元の証跡を残したまま Work Item の状態に従って再検証します。同じ版番号だけで完了とはみなしません。旧 Runtime に拘束された途中の操作は、新 Runtime でそのまま再実行せず、対応する復旧経路を確認します。

## Repository migration

まず `ai-cockpit migrate plan --repo <path>` を実行し、command が要求する明示的な approval 付きで reviewed plan だけを適用します。Migration は Contract、evidence、decision、knowledge、archive history を保全し、Runtime version の変更だけを理由に古い evidence を書き換えません。未完了/非互換の場合、read-only diagnostics は使えますが、stateful lifecycle write は fail closed です。

Reference source の installer、`Makefile.ai`、Python module、provider marker file は Rust repository にコピーしません。semantic boundary は shared external Runtime と isolated repository Protocol です。

したがって reference source の installer/Make command は説明用の reference material です。
installed binary、immutable Release evidence、明示的な `--repo` command を使用してください。
