---
author: AI Cockpit maintainers
title: "Pending parity と過去のソース"
description: "Pending parity と過去のソース"
audience:
  - adopter
  - contributor
  - maintainer
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
---

# Pending parity と過去のソース

[元の手順と経路](agent-workflow.ja.md) · [English](agent-workflow-parity.md) · [简体中文](agent-workflow-parity.zh-CN.md)

## Pending parity 登録

`docs/reference/pending-parity-registry.json` は、同じ scope の PR に三言語 parity row を
安全に追加できない archived code Work Item のための厳密に型付けされた一時 bridge です。
parity evidence ではなく、Implemented を意味しません。各 entry は repository、完全な
Work Item ID、GitHub PR、Contract base、canonical finalization head、正確な
archive/evidence/finalize path、3 つの正確な `In progress` row、RFC 3339 created time を
束縛します。`headRevision` は canonical receipt の PR、branch、worktree head と一致し、
`registryBaseRevision` は registry だけを変更する 1 commit の直接の親を別に束縛します。

通常の archive、verification、finalization 検証が常に先に実行されます。正確な feature
branch または pull-request entry だけが 3 つの `missing_parity_entry` を
`pending_parity_registration` に置き換えられます。unknown/duplicate field、foreign
identity、unsafe/symlink path、missing/mismatched record、別 ancestor、registry 以外の
append、partial parity、malformed JSON は fail closed です。default branch、merge 後、
またはいずれかの parity row が存在すると entry は `stale_pending_parity_registration`
になります。後続 change は 3 言語 row を原子的に追加して entry を削除し、predecessor
の `.ai` record を書き換えません。

parity を変更する Work Item は別の self-contained route を使用します。Contract の
scope/acceptance または active Summary の changed paths が
`docs/reference/reference-parity*` か parity registration を所有すると明示した場合、light
governance gate は verification 前に 3 つの lifecycle-bound row を要求します。standard と
strict は同じ static check を継承します。通常の code Work Item は `active_non_parity` と分類
され、documentation scope を強制されません。各 row は将来の archived Contract、verification、
canonical finalize、close path を列挙し、条件付き status
`In progress → verified close 後 Implemented` を使います。Git は row commit が verification
evidence の追加より厳密に前であることを証明しなければなりません。missing、partial、wrong
status、foreign path、post-archive-only row は fail closed です。同じ row を変更せずに active、
awaiting merge/close、closed の state を表現でき、archived evidence を書き換えません。この
route は pending registry の default-branch stale rule を緩和しません。

実運用では最低 2 つの commit を使います。最初の commit で三言語の conditional parity row と
documentation registration を先に記録し、その commit が feature branch から参照できることを
確認してから verification を実行し Runtime evidence を追加します。row registration と
verification evidence を同じ commit にまとめてはいけません。順序を誤った場合は immutable
delivery を保持し、履歴を書き換えず明示的な recovery successor を作成します。

Pull-request merge ref は default branch と feature snapshot を結合した tree であり、feature
snapshot の replay ではありません。default branch が後続の authoritative lifecycle decision
を追加する場合、各 parity row は pre-merge receipt を保持しながら、その decision も列挙する
必要があります。push head が green でも後続 close path の欠落は fail closed です。Runtime
recovery successor は predecessor bytes を保持し、delivery を昇格する前に正確な
base-plus-feature topology を検証します。

Recovery evidence は記録時だけでなく読み取り時にも再検証します。current recovery
candidate が Outcome projection または superseded archive behavior に影響する前に、Runtime
は regular-file/filename 境界、repository と current Runtime identity、predecessor の
Contract/Summary/Outcome/Events digest、timestamp、decision shape、正確な successor Contract
binding を再確認します。malformed、foreign、stale、tampered、ambiguous な candidate は安定した
`recovery_decision_invalid` 境界となり、active artifact を移動できません。historical archive
の immutable bytes と historical projection は保持され、この current-read rule が遡及的に
書き換えたり再分類したりすることはありません。

新しい Runtime が作成する successor には `predecessorWorkItemId`、
`predecessorContractDigest`、`recoveryDecisionPath` が必要です。これらの field より前に
作成された historical successor は、recovery receipt が predecessor/successor/repository の
digest を正確に bind し、successor に検証済み archive、strict verification evidence、confirmed
structured close が揃う場合だけ互換になります。新しい append-only supersede receipt には
`successorBindingMode: legacy_terminal_evidence` を記録します。欠落、foreign、stale、malformed、
symlink、または不完全な terminal evidence は `recovery_decision_invalid` のままです。これは
明示的に限定された historical compatibility projection であり、無条件の green ではなく、
predecessor bytes も書き換えません。

`retry` は明示的な lifecycle transition であり、green の宣言ではありません。失敗した
gate が active item を `finish_ready` に残した場合、Runtime は現在の Summary だけを合法な
`checkpointed` retry point に戻し、一時的な失敗 projection を消去します。blocked Outcome
と predecessor digest は append-only recovery receipt が参照し続け、新しい current Outcome
には fresh な `verify` と `finish` が必要です。それ以外の lifecycle state からの retry は
拒否されます。superseded manifest はコピーされた report digest を直接 bind するため、
生成された task-report digest を埋める目的で歴史的 Outcome bytes を書き換えません。

`finish.lifecycle` failure の後に人が認可した retry を行う場合、Runtime は明示的な
`recoveryRetryPending` marker を設定できます。この marker は記録済み recovery receipt
に対する fresh な verification を一度だけ許可するもので、green の preflight を合成しません。
置換 report と event binding が成功した後にだけ `finish` が marker を消去するため、途中までの
retry は可視のまま recovery できます。

Merge は Work Item の close ではありません。hosted check が通った後、正確な
branch と worktree は別の resource-finalization 境界で処理します。

```text
finalize-plan → finalize → finalize-verify → close
```

これは Runtime が提供する command です。すべて `--repo` を明示し、型付きで
identity-bound な context/receipt を要求します。暗黙の削除は行いません。Work Item は
verification 後にだけ archive でき、`finalize-verify` が identity-bound な `Deleted`
receipt を受理した後にだけ close できます。`Retained` は中間の merge observation または
旧 record の legacy fact に限られ、新しい close を認可しません。旧い close 済み record
だけは上記の限定的な deleted reconciliation を append できます。Archived verification
evidence は不変の historical truth として保持され、Runtime upgrade 後に current result として
再検証されません。新しい finalization receipt は close を実行する Runtime に必ず bind されます。
`pending:<stable-reference>` provider sentinel も `unknown` と同じ provisional であり、`finish` や `archive` を通過できません。verification と terminal lifecycle evidence を記録する前に、正確な reviewed resource context に置き換えてください。

structured close の後には、controlled documentation projection と default-branch
terminal check が必要です。

```text
close → promote closed docs → terminal CI
```

synchronized detached closure context で `cargo run --locked --offline -p
cockpit-repository --bin cockpit-promotion-evidence-input -- <repo> <id> --promote`
を実行し、続けて `cargo run --locked --offline -p cockpit-repository --bin
cockpit-promotion-evidence-input -- <repo> --check-all` を実行します。Rust command は regular non-symlink の
archive、verification、linear finalization、sequence-2 deleted、merge、structured
close identity を先に検証します。write boundary は exact 3 Work Item documents の
machine-owned lifecycle frontmatter と、3 reference-parity documents の exact Work
Item row だけです。body prose や `.ai` lifecycle truth は rewrite しません。invalid
input は write 前に fail closed となり、stale projection は quality gate に失敗します。
これは explicit repository workflow command であり、Runtime Core による自動 Markdown
mutation ではありません。

有界な terminal exception があります。documentation-promotion Work Item の archived
Contract が、自身の三言語ページと三つの parity ledger を含む正確な docs-only scope を
持つ場合、その Work Item 自体が projection boundary です。close 後も pre-archive の
conditional row は意図的に残り、`--check-all` は terminal evidence を検証しますが、
同じ Work Item を書き換えるための再帰的 successor は作成しません。混在、wildcard、または
不正な scope は通常どおり fail closed です。

## 完全な旧 v1 source の登録

正確な destination に現在の権限がある場合だけ[旧 v1 source 登録コマンド](commands.ja.md#旧-v1-source-の明示的な現時点登録)を使います。完全な独立 source と full commit を保持し、write 前に元 plan と記録 bytes を別途保存します。登録は現在の `explicit_attestation` であり、履歴 producer・時刻・検証・provider facts を保持します。

read-only plan と明示 record は別の操作です。R を G より先に公開します。後の合法な Retained→Deleted は同じ guarded finalization writer で E を固定してから T を公開します。部分状態では独立保存した元 bytes/digest に bind する `resume` または `resume_extension` を使います。root 修復の pending は不完全な extension の承認でも closed/scope 解放でもありません。公開結果が不確実なら status を再読し、canonical file を保持します。

完全登録後は元 source を online に保つ必要はありません。明示 external dependency は引き続き検証が必要です。ordinary close・v2・未登録 v1 は自動移行しません。すべての local 登録 anchor の同時消失や rollback は検出できません。strict field と有限 budget はコマンド reference を参照してください。
