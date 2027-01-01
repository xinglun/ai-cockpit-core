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

**現在のソースでの境界。** ルールの提出と保護された実行は別です。この手順は現在のソースに基づき、インストール済みの版や接続済みのツールで使えることを保証しません。

このページは、リポジトリに追加の制限が必要なときだけ参照してください。対応する管理対象の経路の基本保護に、任意のプロジェクトルールは不要です。AI Cockpit Core が強制できる範囲と、検出にとどまる範囲は[機能と保証](../capabilities.ja.md)を参照してください。

主チェックアウトの初回セットアップで、`attach` は空の任意テンプレート `.ai/rules.template.toml` を用意します。テンプレートはプロジェクトルールとして読み込まれず、ルールも有効になりません。追加制限が不要ならそのままで構いません。利用する場合は、変更を `.ai/governance/rules.toml` に用意し、必要な受入ケースを追加してから申請してください。

## 下書きを用意する

下書きは通常の[リポジトリ設定](../protocol/v1/specification.ja.md)とは別です。下書きの配置先は `.ai/governance/rules.toml` です。次は Core のパーサーが受理する記述例です。識別子は例示であり、実在するデータや宛先を示していません。パス、URL、コマンド、秘密情報は書き込まないでください。 以下の schema 1 の例はルール構文の説明用であり、そのまま公開できる候補ではありません。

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

対応する提出経路には schema 2 とルールごとの明示的な受入ケースを使います。[ネイティブテストの例](../../crates/cockpit-cli/tests/rule_review_execution.rs)には、一致する操作、別の操作、権限がない場合が含まれます。これはインストール用のルールではありません。

リンクされた Work Item の checkout で、対象のルールファイルだけを stage します。通常の経路では `--task-caller` を付けずに `ai-cockpit submit-project-rule --repo <checkout> --work-item <id>` を実行します。ルールファイルは Work Item の Contract 範囲内でなければなりません。AI Cockpit は stage 済みの正確なバイト、現在の認可、審査と受入ケース、設定済みのローカルまたは正規 SSH Git 宛先を検証します。結果が未確認なら書き込みを繰り返さないでください。

保存、stage、ローカルコミットではルールは有効になりません。この提出経路は審査済み候補の正確な内容を設定された Git 宛先へ書き込み、読み戻せますが、ホスティング側の排他的な公開制御、プロジェクトルールの登録状態、有効化は証明できません。結果の `hostAccessControl:false` と `projectRuleActivation:false` は、候補の Git 公開が有効化の証明ではないことを示します。リモートにファイルがないだけでは未登録であることの証明になりません。保護対象の作業範囲と実行には、リポジトリ・宛先・参照・同期した正確な内容に結び付いた、独立して信頼できる現在の登録状態とルール権限が必要です。権限未確認、登録済みルールの欠落、変化、観測不可は許可ではありません。未登録が確認できたプロジェクトは製品ルールのみを利用でき、保護対象外の通常作業は新たな承認なしで続行できます。[保護されたホスト連携](hosted-object-effect.ja.md)を参照してください。ルールは制限を追加できるだけで、操作を許可したり Core のルールを上書きしたりはできません。

保護の維持は選択条件と制約を比較して判定します。ID だけの変更は維持とみなします。ルールの追加だけ、または `require_review` から `deny` への強化だけなら変更の判断は不要です。削除、元の保護を維持しない操作種別・対象・宛先の変更、`deny` の緩和は維持の判定に通りません。他の条件を満たした `submit-project-rule` はその変更に限った承認を待ちます。審査を経ずにファイルが削除された場合は最後の記録と比較します。履歴が読めなければ維持を確認できません。

予算の追加だけなら判断は不要です。既存の公開予算の削除や変更は容量を減らす場合も判断が必要です。登録済み予算が消失した通常の提出も判断を要します。委任された提出は登録済みの予算を使います。その予算の消失、容量限定以外の予算、容量枠への参加を確認できない場合は委任された提出を拒否します。判断でこの検査を省くことはできません。一方、通常の Contract 審査と管理下のブランチ公開は、承認を経ないルール削除やプロジェクトルールによる禁止を確認すると拒否します。

判断を待てるのは各 Work Item の最新の提出だけです。判断コマンドは MCP ツールとして提供しません。後から拒否すると未使用の承認を取り消せます。判断待ちの提出時に現行ルールと提案ルールを `.ai/decisions/<work-item>.rule-change.json` に記録し、`awaiting_approval` を返して何も公開せず、Work Item の状態に人の判断が必要であることを表示します。Agent はそこで停止します。プロジェクトルールの責任者は `ai-cockpit work-item rule-change-decision --repo <path> --id <work-item> --request <request> --human-decision approve_rule_change --actor <name> --authority-source <source> --reason <reason>`、または `reject_rule_change` で指示を記録し、承認後に変更していないルールを再提出します。判断は一つのブランチ先端に対する一つの要求にだけ有効です。その要求に対する現在の判断が拒否である間は公開できません。

ルール変更の判断が必要な場合、AI Cockpit はコミットの作成や送信に先立ち、その変更に対する承認記録を確認します。入口の外は保証しません。判断は自己申告であり（`independentApprovalVerified:false`）、Git の認証情報を持つ者は Agent を含め、判断を記録することも、リモートへ直接 push することもできます。Agent は自分の判断で決定を記録してはいけません。

Work Item ブランチ自体の push については [Work Item ブランチの公開](branch-publication.ja.md) を参照してください。
