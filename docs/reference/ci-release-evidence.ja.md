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

### 形式検証のレビュー証拠

Maintainer 向けの proof-review ツールは、Verus の各 object を正確な proof root、共有ルール、登録済み production input、driver phase に束縛します。driver は全ての期待する positive symbol を確認し、登録済みの negative configuration をそれぞれ独立して実行します。反例は意図した assertion diagnostic が正確な source location に発生した場合だけ受理します。specification helper は証明済み定理ではなく定義として記録します。

初期レビューや保留中の source review は受理済みの証明ではありません。独立して受理された object をレビュー台帳で再利用できるのは、現在の input binding が不変で、proof kind が一致し、独立に固定された台帳 digest が実在する content-addressed solver receipt と review receipt を束縛する場合だけです。solver receipt は生の出力と正確な phase を、独立 review は同じ object、input、solver receipt を束縛します。digest の形式だけでは証拠になりません。stale、欠落、未解決、unknown は受理済みとして再利用できません。これらは外部承認者の認証や、Git、filesystem、process、OS の物理的事実の証明ではありません。それらには native observation と固有の証拠が必要です。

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
