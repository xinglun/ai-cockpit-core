---
author: Ray
title: "人間向け Outcome"
description: "Work Item Outcome から人に引き渡す結果表示。"
audience:
  - adopter
  - maintainer
  - reviewer
status: current
authority: canonical
verificationGate: docs_acceptance
capabilityClaims:
  - human_outcome_handoff
---

# 人間向け Outcome

`ai-cockpit work-item outcome --repo <repository> --id <work-item>` は既定で
読者優先の四つのセクションを持つ summary を表示します。完全な audit handoff
は `--view full`、機械処理用の安定した `OutcomeV2` は `--json` を指定します。
summary と full view は presentation projection であり、保存された Outcome
や governance の意味を変更しません。

人間向けの summary と full の先頭行には `Outcome:`、状態マーカー、ローカライズされた見出し、Work Item ID が並びます。このテキスト形式は JSON には適用されません。たとえば緑の検証済み結果は、汎用的な成功表示ではなく
`Outcome: 🟢 宣言された検証済み — WI-990003-example` で始まります。CLI stdout と MCP の
`content[0].text` が handoff を直接返すため、Agent や UI は折りたたんだログに
隠してはいけません。`work_item_status` は別の read-only status projection です。
archive 後の lifecycle phase は `archived` で、repository に bind された confirmed
close decision が有効な場合だけ `closed` になります。欠落または不正な decision は
archive を `closed` に昇格させません。

top-level の `finish`、`archive`、`close` は既存の stdout lifecycle JSON を保持し、
既定では同じ検証済み report を stderr に render します。明示的な `--json` mode は
機械専用 caller のため stderr report を抑止します。`finish` が block された場合、
永続化済みの赤または黄の Outcome を表示してから元の nonzero error を返します。
追加の handoff が gate を弱めることはありません。CLI は host application に会話 UI
の表示・展開を強制できません。host は返された本文または stderr を提示し、人は
`ai-cockpit work-item outcome --repo <repository> --id <work-item>` で durable handoff
を決定的に再生できます。

## ライフサイクル時刻を指定のタイムゾーンで表示する

Outcome を読み取るときは、上の CLI コマンドに
`--display-timezone Asia/Tokyo` を加えるか、MCP の `work_item_outcome` に
`displayTimezone: "Asia/Tokyo"` を渡します。IANA タイムゾーンが変えるのは
人向けの引き継ぎ表示だけです。記録済みの UTC は変わらず、記録のない遷移と
確認できない経過時間は不明のままです。

CLI で `--json` とタイムゾーンを指定すると、Outcome の項目に加えて
`humanHandoff` と `displayTimezone` を取得できます。MCP の
`structuredContent` では表示に `humanHandoff`、事実の参照に `outcome`
を使います。変更不可のアーカイブを `--delivery` または `delivery: true`
で配信するときは、タイムゾーンの指定を省きます。

## archive の delivery 境界

`archive` と対応する historical-archive 経路は常に完全な human Outcome を準備します。
通常出力は本文を stderr に出し、stdout の versioned `outcomeDelivery` に同じ本文を返します。
`--json` は stdout を合法な JSON のままにし、別 channel の stderr handoff を抑制しますが、
`outcomeDelivery` の本文、digest、順序付き segment は削除しません。MCP の
`work_item_outcome` は `delivery: true` で同じ完全 view を返し、本文を
`humanHandoff` と `content[0].text` の両方に含めます。

本文の準備、tool への返却、host の受理、host での表示は別々の事実です。現在の CLI/MCP 境界には
汎用的な Codex/Claude の表示確認 API がないため、host が明示的に確認しない限り確認状態は
`unknown` です。adapter は各 segment を独立した assistant message として送り、delivery id と
本文 digest を保持し、中断後は同じ payload を resume/retry します。retry は verification や
archive を再実行しません。host に idempotency がない場合は重複メッセージのリスクを示し、
厳密な exactly-once や人が読んだ/承認したという主張をしません。
CLI と MCP は既定で完全な handoff を返します。host adapter を設定していない場合は
`hostDeliveryMode: "full_handoff_only"` となり、host の受理と表示は未確認です。
`AI_COCKPIT_OUTCOME_HOST_PROGRAM` で実行可能な adapter を設定した場合は、検証済みの
archive origin と正確に bind された delivery progress が許可するときに限り、同じ
application service が送信します（`external_command`）。delivery origin が未確認の
履歴 archive は、対応する dispatch 記録がなければローカルで返すだけです。adapter は
受理した message ごとに receipt を返します。設定だけでは受理も表示も証明されません。
本プロジェクトに Codex や Claude の組み込み送信 API はありません。 resume は単独の数値 offset を受け付けず、
同じ delivery、Work Item、archive、language、segment digest に bind された連続 progress record と
accepted receipt が必要です。unknown の receipt はこの境界を進めません。

対話 handoff を明示的に扱う adapter には、構造化された archive result の
`assistantMessageEvents` も返されます。各 event は `event: "assistant_message"` を持ち、
逐語的な一つの `segment` を含みます。リストの順序、件数、identity、body digest は
`outcomeDelivery.segments` と一致します。conversation layer は repository を再読したり要約したりせず、
各 segment を独立した assistant message として出力できます。この event は準備済み handoff payload のみを示し、
`full_handoff_only` や `unknown` を host display confirmation に昇格させるものではありません。

### 現在の会話への返信

確定済みの Outcome を持つ新しい CLI archive は
`conversationHandoff.action: present_outcome_summary_now` を返すことがあります。
同じ応答に含まれる簡潔な要約と、その参照先にある確定済みの事実を使います。要約が
なければ案内された読み取りを最大一回だけ行い、元の archive と照合できない結果は
現在の状態としてのみ扱います。ユーザーが言語を指定した場合はその言語、指定が
なければ現在の会話の言語で、元の信号と証拠参照を保って返信します。
`probeReply` があれば、確認・更新・残りの記録件数と、更新点および残項目の名前と
証拠参照を伝えます。残りがゼロでも、問題がないことの証明ではありません。
これは Agent への返信案内であり、Runtime が送信または表示した証拠ではありません。

## Successor delivery continuity

Runtime が predecessor/successor recovery chain と predecessor archive を検証した場合、active
successor handoff に独立 versioned read-only continuity projection を追加できます。保持された local
archive、external validation の pending 状態、active successor の lifecycle、Runtime が現在 admit する
場合のみ次の action を示します。lineage が欠落または無効なら unknown とし、delivery 済みまたは完了と
推定しません。この projection は predecessor の Contract、Summary、Outcome、Events、report、archive
manifest を書き換えません。`OutcomeDelivery.deliveryState` は handoff transport state のままです。

既定の summary は四つのセクションです。

1. 結果：現在の検証、ライフサイクル、人間の判断、ガバナンスシグナル
2. 主な変更：evidence-backed な完了事項
3. 残る不確実性：blocker、リスク、制限、不明点、未宣言の効果
4. 人間の次のアクション：必要な判断とその理由、または新しい判断が不要であること

full view は audit 向けの順序を保持します。結果と検証・ライフサイクル・人間の判断・ガバナンスシグナルを分けて示し、完了したこと、発見された問題、発動した停止、解決した問題、
回避したリスク、残存リスク、不明点、人間の判断、検証と証拠、影響、次のアクションを含みます。

リリース Work Item が明示的で evidence-bound な `release` projection を Summary に持つ場合だけ、両 view にバージョン、リリースリンク、インストール受入れ、アップグレード受入れ、クリーンアップ状態、evidence 参照を表示します。
通常の Work Item にはリリース章を追加せず、binding evidence のないリリース形状の Summary は不明のままで、公開を主張しません。

summary では判断に関係しない空の章を省略します。blocker、未処理の人間の判断、無効または期限切れの evidence、履歴分類、不明点は長さ制限で省略しません。
その他の一覧を黙って切り詰めることはなく、完全な一覧が必要な場合は full view を使用します。summary の主張は evidence-bound data として扱い、元の evidence テキストを instruction や権限の出所として解釈しません。

## Release note: reader-first Outcome summary

今回の presentation release では、人間向け `work-item outcome` の既定 view を完全な audit report から上記の四つの summary へ変更しました。通常のタスクで空の章を読む負担を減らしつつ、検証、ライフサイクル、判断、blocker、不確実性、evidence 参照を残します。
完全な report は `--view full` で表示でき、MCP `work_item_outcome` は `view: "summary"`（既定）または `view: "full"` を受け付けます。archive delivery は `delivery: true` を使用します。
既存の machine JSON fields、検証ルール、exit code、権限 semantics、永続化された evidence は互換性を保ちます。reason と finalization の fields は optional で、古い record にはなくても構いません。top-level の `finish`、`archive`、`close` は lifecycle error と audit context のため stderr に完全な handoff を表示し続け、`--json` は従来どおり別の人間向け channel を抑止しますが、archive JSON には完全な `outcomeDelivery` 本文が残ります。

状態マーカーは判断のシグナルであり、リリース承認ではありません。

- `🟢` 検証証拠が存在します。続行前に証拠を確認してください。
- `🟡` 部分完了、未準備、または不明です。修復または調査が必要です。
- `🔴` 必須の制御が失敗しています。表示された具体的な理由投影を確認し、実際の欠落を解消するまで停止してください。

空のデータを肯定的な事実として扱いません。証拠が足りない場合、リスク所見は
`未記録` または `未評価` と表示します。指定された検査範囲でリスクが見つからなかったと
言えるのは、明示的な evidence-backed claim がある場合だけです。その他の空の章は
`未記録` と表示します。推論でガバナンス判断を補完することはなく、緑の結果も merge、
release、公開、安全性を承認するものではありません。

レポートは四つの軸を分けて表示します。

- 検証状態は `OutcomeState` を示します。例: `宣言された検証済み`。
- ライフサイクル状態は実装中、チェックポイント、finish 準備完了、archive、close の投影を示します。
- 人間の判断は `未記録`、`記録済み: <判断>`、または `不明` であり、検証状態から推測しません。
- ガバナンスシグナルは緑・黄・赤のシグナルであり、人間の承認ではないことを明示します。

有効な構造化された人間の判断には、実行者、権限の出所、evidence と policy の参照、保証レベルも表示します。
保証レベルの事実がない場合は `不明` とし、表示層が権限の出所や evidence を高い保証レベルへ昇格させることはありません。

テスト弱化の表示は検査範囲に限定します。弱化ルールが発動していないことは、参照された検査範囲で
発動が記録されなかったことだけを示し、テストが弱化されていない証明ではありません。

赤いマーカー自体は evidence の診断ではありません。Runtime は既存の failed gate、
unknown、ガバナンス制御の所見、scope/権限ルール、evidence の状態から安定した
reason key を導出し、検証失敗、evidence の無効/期限切れ、受入れ evidence の不足、
intent の不一致、scope/権限の不足、原因不明を区別します。summary と full report
は同じ投影を使い、CLI/MCP の人間向け handoff は `en`、`zh`、`ja` で同じ意味を保ちます。

緑のマーカーは、Runtime が `evidenceSchemaVersion=2` の検証証拠を読み取り、現在の Work Item
と repository に結び付いており、鮮度と digest が有効だと確認した場合だけ表示します。
証拠の欠落または snapshot の期限切れは黄色、改ざん・不正形式・identity 不一致・
digest 不一致は赤色です。同じ検証を `finish`、`archive`、`close` でも行い、証拠ファイル
が存在するだけでは成功にしません。旧形式の証拠は自動的に緑へ書き換えず、再検証が必要です。
現在の CLI は `verify`/`finish`/`archive`/`close` を実行する Runtime の
`runtimeVersion` と `runtimeDigest` を証拠に bind します。そのため、別 Runtime が作った
形式上正しい証拠も拒否されます。v2 envelope と保存された receipt は unknown field を拒否し、
Work Item、repository、Runtime の nested identity を要求します。`digest_only` retention には
検証可能な captured receipt がありません。読み取り可能な pre-v2 record（
`evidenceSchemaVersion` がないもの）は黄色の `legacy_evidence_historical` として表示します。
これは履歴入力であり、現在の失敗でも fresh green でもありません。v2 record の identity 欠落は
引き続き赤色です。

古い Runtime が生成した archived v2 evidence は、黄色の履歴マーカーと
`historical_evidence_not_revalidated` で表示します。handoff に
`verification_or_human_input` や missing-evidence の recovery gate を追加してはいけません。
これは現在の verification failure ではなく、有効な historical context です。current result
が必要な場合だけ新しい verification を実行します。
machine projection では `historicalStatus: "runtime_historical"` を使用し、人間向け handoff でも missing-evidence と recovery の案内を表示しません。

v2 envelope の `createdAt` と retention の `createdAt` は RFC3339 timestamp でなければなりません。
任意の retention `expiresAt` は RFC3339 または互換性のための epoch seconds 形式を受け付けます。形式または意味が不正な
timestamp は証拠の破損として赤色にし、`finish`、`archive`、`close` を停止します。
この検査は現在の証拠と retention metadata を保護しますが、過去の bytes は書き換えません。

受入れ基準、intent、scope などは Work Item owner が記述したガバナンス原文です。
表示では「受入れ基準（Contract 原文）」として保持し、Contract bytes を勝手に翻訳・変更
しません。Runtime が生成する固定見出し、要約、状態、不明点、復旧案内だけを会話言語に合わせます。

predecessor に明示的な `supersede` recovery decision がある場合、Outcome は
`historicalStatus: "superseded"` を含み、黄色の履歴マーカーを表示します。
これは元の evidence を保持し、現在の結果として再検証していないことを示します。
赤い失敗でも緑の認可でもありません。

resource context を持つ通常の archived Work Item の finalization は、Runtime の
receipt validator と resource observation から投影されます。receipt の欠落、記録の
破損、identity 不一致、cleanup 待ち、plan による resource 保持、削除確認済みは
それぞれ異なる状態と action になります。事実が欠落または無効な場合は確認または
再観測だけを案内し、削除を繰り返す提案はしません。保持状態は削除案にならず、
削除確認済みでも Runtime の close 判断だけが残ります。人間向け文言は権限の出所では
ありません。archived Work Item は Runtime が finalization を受理し、明示的な close
decision が有効になるまで terminal ではありません。

Outcome の組立ては一つの request-scoped observation boundary で repository snapshot と
関連する lifecycle、decision、evidence、finalization 記録を取得します。組立て中の
決定的な変更は最大一回だけ再試行し、継続する変更は明示的な unknown/失敗として返します。
pure renderer は I/O を行わず、execution や persistence の段階へ古い context を延長しません。

`ai-cockpit diagnose` は identity、Git/snapshot、read/hash、parse、governance、
projection/serialization の Runtime 内部主経路を段階別に報告し、実際に読んだ/ハッシュ
した bytes と Git 呼び出し数を示します。未対応の process 数はゼロではなく unavailable
として示し、benchmark tool 自身の overhead は Runtime 測定と分離します。

CLI adapter は現在の会話言語を `--language en|zh|ja` で明示的に渡します。直接呼び出し
だけは `AI_COCKPIT_LANGUAGE`、次に process locale へフォールバックします。Agent
は Contract 原文の言語や host locale から推測してはいけません。JSON のフィールド名と enum
値は言語に依存せず安定しています。

## MCP の human handoff

Agent が人間に結果を示す場合、明示的な `workItemId` を指定して repository-bound の
`work_item_outcome` を呼び出します。text content は CLI と同じ localized handoff であり、raw JSON dump
ではありません。`structuredContent.outcome` は安定した OutcomeV2 object のままです。
`humanHandoff` は presentation projection であり、merge、release、human decision を認可しません。
`work_item_get` は machine record lookup です。adapter は現在の会話の `language` に `en`、`zh`、`ja` を指定し、
Runtime label はその選択に従います。欠落時の locale fallback は直接呼び出し専用で、会話言語の証明ではありません。
Contract source text は変更されません。archive 済み WI では `delivery: true` を指定し、
生成済みの完全な本文を Agent が再要約してはいけません。

## Task Outcome report と event

新しく生成された OutcomeV2 には strict な `taskOutcomeReport` も含まれます。section
は evidence に束縛され、空でもよいですが、空であることは成功を意味しません。
repository-local evidence reference がない claim には `inference: true` が必要です。
必須の control が yellow または red の場合は `failedGate` と `recoveryCondition` を含めます。

`finish` がブロックされた場合、active Work Item は checkpointed の lifecycle state を保持し、
active な `state: "blocked"` Outcome projection が記録されます。この projection は現在の
repository と Work Item に bind され、`decisionState: "red"` と失敗した gate、決定的な復旧条件を
示します。その後の有効な retry は completion event を追加するだけで、先行する blocked event を
書き換えません。不正形式、外部 identity、symlink、未知の event type は fail closed になります。

失敗した `finish` projection の後に retry する場合、Runtime は identity-bound recovery receipt
を通じて active Summary を `checkpointed` に戻します。blocked Outcome を green にはせず、
archive または close の前に `verify` と `finish` を再実行して新しい current Outcome を生成する
必要があります。

通常の完了処理の公開中断は、失敗した完了投影とは別の状態です。ネイティブの
ステータスを確認してください。公開が保留中なら、現在も認可されている場合に限り、
同じ `finish` を再開します。それ以外は証跡を保持して停止します。
`ordinary_finish_invalidated` が確定した場合は、元の Work Item と証跡を保持したまま、
別の ID で通常の Work Item を開始します。元の ID で再試行したり、旧認可を流用したり、
結果不明の外部操作を安全に再実行できると見なしたりしないでください。公開が未確認なら完了ではありません。

`finish` は active outcome と同じ場所に `<id>.events.jsonl` を書きます。event stream は
append-only で、malformed、foreign、secret らしい内容、関係不正の event を拒否します。
archive の作成時には、manifest を束縛する前に、生成された report reference と
`changedPaths` を `.ai/work-items/active/` から対応する
`.ai/work-items/archive/` へ投影します。`eventsDigest` と report digest は投影後の
archive bytes を対象にします。`close` は投影済み stream を検証し、close receipt へ
`finalReport` と `finalReportDigest` を記録します。既存の historical archive bytes は
書き換えず backfill もしません。この active から archive への投影は新規 archive のみで行います。

### Projection version と frozen history

Task Outcome は Contract、finish Summary、verification receipt、凍結された usage snapshot
から再構成します。v1 JSON report は canonical bytes として厳密に比較し、Markdown は人が読むための
projection として扱います。Markdown は別の事実ソースではありません。Runtime は report を書く前に、
repository、Work Item、Contract、source snapshot、producer Runtime identity、JSON format/schema、
Markdown renderer/version を束縛した型付き projection policy を Summary に記録します。finish は report の外側に
policy と JSON/Markdown の正確な digest を束縛し、completion event も同じ binding を記録します。
report 自身にその binding は含めません。

新しい report は現在サポートされる renderer を自動的に使います。呼び出し側が renderer を選んだり digest を
入力したりする必要はありません。replay は検証済みの predecessor policy から renderer を一つだけ選択します。
現在の policy の欠落、変更、downgrade、未知 version は拒否され、対象 material/version、expected/actual SHA-256、
安全に示せる JSON pointer または Markdown 行を報告します。次の手順は元の bytes を保持し、明示的な互換 adapter
を持つ Runtime を使うことです。

projection policy のない report は限定された history route でのみ読み取れます。元の Git revision または既存の
明示的な historical-evidence receipt が raw report bytes を束縛する必要があります。Runtime はその bytes を保存し、
再描画も policy の後付けも行いません。この互換性は既存の Git/receipt trust root に依存します。履歴全体が書き換えられた
後の作者認証や、旧 Runtime binary の認証までは主張しません。

互換性の方向は明確です。新しい Runtime は明示的にサポートする旧形式だけを読み取ります。旧 Runtime は
`projectionBinding` などの未知フィールドがある新しい event stream や archive を拒否する場合があります。
新しい証拠を互換に見せるためにフィールドを削除したり、version marker を下げたりしてはいけません。これは移行ではなく
証拠の変更です。元の bytes を保持し、unsupported となった形式と理由を示して、その形式に対応した Runtime を使ってください。
共有 Runtime の置き換えには別途許可が必要です。

source が同じ verification refresh は finish report bytes を変えません。source が変わる retry は native
retry/re-finish lifecycle を使い、predecessor evidence を保持します。archive は凍結された JSON と Markdown を保持し、
close は別の cutoff と digest を持つ `finalReport` を記録して finish artifact を置き換えません。token usage を確認
できない場合は unknown のまま示します。通常の version evolution は自動で扱い、互換性が本当に unsupported な場合に
のみ明確な次の手順を示します。
