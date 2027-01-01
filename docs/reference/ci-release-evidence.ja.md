---
author: Ray
title: "CI と Release Evidence"
description: "ownership を明示した provider-derived CI と public Release evidence。"
audience:
  - adopter
  - maintainer
status: current
authority: canonical
verificationGate: docs_acceptance
keywords: [ai-cockpit, ci, release, evidence]
---

# CI と Release Evidence

CI/Release record は delegated evidence です。authority は hosted provider と正確な公開
artifact にあり、PR body、Agent message、local の「passed」主張にはありません。Rust Runtime
は record を bind/validate できますが、GitHub Actions や enterprise approval system を
代行しません。

## CI evidence

versioned `tests/ci/repository_gate_manifest.json` と CI route は repository、Contract、
base revision、head revision、ordered gate ID、route/manifest digest を
bind します。final gate report は required gate と result を一つずつ記録します。Hosted
adapter は provider workflow run、job 名、job conclusion、正確な head SHA も保持します。

Required job は明示的な集合です。skipped/failed job は aggregate を green に見せるために
省略せず、record に残します。aggregate conclusion は全 job result と failure reason に
一致しなければなりません。PR body や人間の prose は provider run の代わりにならず、local
fixture も hosted assurance に昇格できません。

開発時の CI は、検証対象の Git 差分とその影響範囲からチェックを選びます。
影響を確定できない場合は検証範囲を広げ、未検証を成功とは扱いません。
Release は登録済みの全チェックを改めて実行し、開発時の CI 結果を再利用しません。

独立したクリーンソース Release では、受け入れ済み main の CI はソースの起点のみを証明します。Linux x86_64/ARM64、macOS Intel/ARM64、Windows x86_64 それぞれのネイティブ環境で適用対象の全ゲートを実行し、環境限定ケースの別環境の実行証拠を含む正確な 5 つの台帳を同一ソースツリー・計画 digest・run attempt に束縛して集約します。失敗や欠落は例外とせず、リリースブランチで修正後に全量 Release を再実行します。不変タグの作成は集約と成果物受け入れ後です。

チェックの選択は権限の付与ではありません。repository に紐づく判定は Rust Contract gate が担います。

### Pull Request の lifecycle lane

CI selector は `selectionMethod` を記録し、quality は検証を始める前に event stage および Contract path との整合性を確認します。active PR Contract は candidate Runtime verification、Rust Contract gate、およびその verification receipt に束縛された repository package coverage を使います。archived PR Contract は checkout した source に対して既存の読み取り専用 Rust Contract gate を実行し、新しい Work Item verification の開始や履歴 receipt の再利用を行わず、現在の head の repository gate と package coverage を実行します。通常の PR と main push も Contract receipt なしで必須の repository/package check を保持します。未知の method または event/Contract path の不整合は package execution 前に失敗します。archive や receipt の欠落は Contract gate の省略を許可しません。

以前の active head で成功した run は、後の archived head の証拠にはなりません。失敗も含め両 provider run と正確な head identity を保持し、現在の必須 job と receipt に基づいて merge readiness を判断します。

### 変更と証明のレビュー証拠

外部サービス、repository variable、secret は不要です。ガードレール
(`cockpit-guardrail`) は、検証対象の commit を `tests/ci/guardrail/` に記録された直近の受入済み
基準と比較します。変更されたすべての source は変更決定で指名されていなければなりません。その決定は
実装に関与していないレビュー担当が変更前に受入れて commit し、変更後に commit された内容そのものを
受入れる必要があります。移行台帳も同じ扱いで、過去の決定は追記のみ、commit 履歴に現れる二つ目の基準連鎖の起点は拒否します（履歴の書き換えは検出できません）。
「変更前」は commit の祖先関係で判定するため、作者が組み替えることは可能です。変更された純粋規則には
登録済みの Verus 証明が必要で、証明済みの file は存在する限り証明を保ち、削除する規則には後継の証明か
撤回の明示が必要です。純粋規則は file 名（`rule.rs`、
`*_rule.rs`）か、すでに証明が compile していることでのみ識別します。新規・変更の repository Gate は
登録規則に合格する必要があり、宣言した入力は「それを観測しうる実行項目が manifest にある」範囲まで
しか確認しません。Release では未移行の Gate もすべて拒否します。報告は commit、tree、Gate
manifest、形式仕様、固定 toolchain を拘束し、正式 job は報告の digest を記録します。

`cockpit-guardrail plan-digest <decision.json>` で審査対象を確認します。ダイジェストは承認欄以外の決定内容を対象とします。事前審査で
ID、基準、要件、パス、義務の種類、Gate ID、廃止項目と範囲修正を固定し、証拠と Gate のダイジェストは後で補えます。
ルートと docs の Markdown、ガードレール記録（基準、決定、レビュー）も、コンパイルに取り込むか
ソースのシンボリックリンクが指す場合はソース扱いです。台帳は常にソースです。後継の証明を
`RuleWithdrawn` で省けるのはソースファイルの追加がない場合だけです。

各後継基準は直前の基準を明示し、その基準に照らした検証に合格する必要があります。
移行台帳には各凍結 Gate を一度だけ登録し、未知の ID は拒否します。
新規 Gate はコマンドの選択内容と義務 ID がそれぞれ一意であることを確認し、独立した承認を受けます。
既存の検証と同じ物理的事実や信頼境界の構造を重複して扱えません。
変更のない承認済み Gate は承認を維持します。凍結 Gate の審査済み範囲修正は
`impactInputs` に限り、一致対象がないパターンだけを除けます。代替の承認後は凍結 Gate を廃止し、承認を撤回しません。
廃止時の物理事実と信頼境界の構造の確認は、新たに承認された Gate または元のコマンドの
選択範囲を網羅する Gate が、ロジックと呼び出し経路は証明または型境界が引き継ぎます。

Verus は登録済みの正例 phase とすべての反例構成を実行し、反例は意図した assertion が正確な
source 位置で発生した場合だけ受理します。

ここでの独立性は手続き上の規則です。記録、判定器、それを実行する CI step はすべて候補から来るため、
作者は自分で受入記録を書くことも検査を弱めることもでき、報告は `process_only` と表示します。人の認証や、
Git、filesystem、process、OS の物理的事実の証明は行いません。

## Release evidence

Release workflow は version、tag、source commit、Cargo.lock digest、target archive、executable
member、checksum manifest、SBOM、provenance を bind します。各 target は期待する archive
layout を持ち、実際に公開された bytes から checksum を再計算します。SBOM/attestation subject
は同一の source と artifact identity を指さなければなりません。tag や upload だけでは stable
public Release ではありません。

Release evidence の state は分離されています。

| State | 意味 | Authorization boundary |
| --- | --- | --- |
| `candidate` | 公開前の staged source/artifact record。 | review を支えますが public Release を証明しません。 |
| `verified` | 正確な source commit と required job/asset の成功を示す provider evidence。 | 公開手順を支えますが、まだ published Release ではありません。 |
| `published` | 正確な public Release と asset set に付いた verified evidence。 | 公開事実であり enterprise certification ではありません。 |
| `failed` | provider/artifact check が失敗し、理由を含む record。 | `verified`/`published` を authorize しません。 |

Post-release adopter harness は別の acceptance receipt を生成し、download した immutable
tag/artifact、binary/archive digest、isolated repository identity、lifecycle evidence、
cleanup/isolation manifest を bind します。成功 receipt はその binary がその adopter を
governance した evidence であり、全 technology stack や全 enterprise environment の coverage
ではありません。

## Ownership と failure

Local Runtime/manifest check は repository evidence です。Hosted run/job result、merge
observation、signing、SBOM publication、attestation、branch protection、enterprise approval は
external/provider-owned evidence のままです。AI Cockpit は提供された identity、origin、assurance、
collection time、digest、validity、raw reference を記録できますが、provider result を作りません。

Missing job、aggregate から隠された skipped/failed job、head/base mismatch、artifact/SBOM digest
違い、checksum の duplicate/missing、malformed JSON、provider-bound evidence のない Release
state は fail closed です。failure receipt と source identity を保持し、published Release を
unpublished に書き換えたり、failed receipt を次の version に再利用したりしません。

Adopter project でも同じです。shared Runtime は project の外部、repository state は `.ai/`
に隔離され、すべての command は明示的な `--repo <path>` を使います。
