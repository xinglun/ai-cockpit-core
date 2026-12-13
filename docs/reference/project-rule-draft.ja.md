---
author: Ray
title: プロジェクトルールの下書き
description: リポジトリの管理者が追加制限を下書きするための手引き。
audience: [maintainer]
status: current
authority: translation
canonical: docs/reference/project-rule-draft.md
verificationGate: docs_acceptance
---

# プロジェクトルールの下書き

**設計プレビュー。** 公開と強制の経路はまだ検証していません。

このページは、リポジトリに追加の制限が必要なときだけ参照してください。設計上、対応する管理対象の経路では、プロジェクトルールを設定しなくても基本保護が働く想定です。AI Cockpit Core が強制できる範囲と、検出にとどまる範囲は[機能と保証](../capabilities.ja.md)を参照してください。

主チェックアウトの初回セットアップで、`attach` は空の任意テンプレート `.ai/rules.template.toml` を用意します。テンプレートはプロジェクトルールとして読み込まれず、ルールも有効になりません。追加制限が不要ならそのままで構いません。利用する場合は、変更を `.ai/governance/rules.toml` に用意し、必要な受入ケースを追加してから申請してください。

## プレビュー：下書きを用意する

下書きは通常の[リポジトリ設定](../protocol/v1/specification.ja.md)とは別です。下書きの配置先は `.ai/governance/rules.toml` です。次は Core のパーサーが受理する記述例です。識別子は例示であり、実在するデータや宛先を示していません。パス、URL、コマンド、秘密情報は書き込まないでください。

```toml
schema_version = 1

[[rules]]
id = "export-1"
effect = "export"
target = "source-data"
destination = "partner"
restriction = "require_review"

[[rules]]
id = "write-1"
effect = "write"
target = "source-data"
restriction = "deny"
```

この下書きは、指定したデータを指定先へ持ち出す前に追加審査を求め、同じデータへの書き込みを禁止します。どちらの操作も許可しません。操作種別は `read_protected`、`write`、`export`、`publish`、`delete` のいずれかです。`destination` は `export` と `publish` に必須で、それ以外では指定できません。制限は `deny` または `require_review` です。ID・対象・宛先は、半角の英小文字・数字・ハイフンで 1〜64 文字、先頭と末尾は英小文字か数字です。ルール ID や「操作種別・対象・宛先」の組み合わせは重複できません。空の下書きは `schema_version = 1` と `rules = []` で記述できます。

たとえば `require_review` を `allow` に変更すると、パーサーは受理しません。追加ルールは許可を与えられないためです。

## いつ有効になるか

保存や構文チェックの成功だけでは、実行時の挙動は変わりません。Core の設計では、権限を持つ管理者が AI Cockpit の審査を受けてから、ルール変更をコミットして保護されたリモートのルール参照に反映します。Gate が権限の逸脱と Core ルールとの衝突を確認し、形式検証にも通る必要があります。ルールが有効になるのは、保護されたリモート参照の更新に成功した時点です。ローカル保存や審査用ブランチへの反映ではありません。

ルールの強制には、操作を止められる実行経路と、現在有効なプロジェクトルールを信頼できる形で確認できることの両方が必要です。ローカルの設定ファイル、古い承認の記録、検知・監査の記録だけでは強制は有効になりません。下書きのパーサーだけでは公開やルールの強制はできません。保護された経路が整っていない場合は、下書きを強制の証拠にしないでください。プロジェクトルールは制限を追加できますが、Core のルールを上書きしたり、操作の許可を与えたりすることはできません。
