---
author: AI Cockpit maintainers
title: "Repository の準備と Agent 接続"
description: "Repository の確認、attach、移行、Agent の接続手順。"
audience:
  - adopter
  - maintainer
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
---

# Repository の準備と Agent 接続

[機能一覧と境界](capabilities.ja.md) · [English](capabilities-setup.md) · [简体中文](capabilities-setup.zh-CN.md)

## 準備手順

### Repository を inspect する

**依頼の例:** 「変更せずに repository state を表示して。」

```bash
ai-cockpit inspect --repo /path/to/repository
```

repository root、Git head、changed paths、tree/diff digest、dependency fingerprint、read/hash
counter、runtime identity を報告します。discover または Git が失敗したら停止し、path を修正してください。

### Repository を attach・observe する

```bash
ai-cockpit attach --repo /path/to/repository
ai-cockpit observe --repo /path/to/repository
```

Attach は minimum の repository-owned scaffold を作ります。

```text
.ai/
├── cockpit.toml
├── project.json
├── agent-interface.json
├── work-items/active/
├── work-items/archive/
├── evidence/
├── decisions/
└── knowledge/
```

Runtime の実装や provider configuration は target に copy しません。初期 profile は
`calibration_required` です。controlled reuse の前に quality command を確認します。

```bash
ai-cockpit profile confirm --repo /path/to/repository \
  --program cargo --args test,--workspace
```

`agent-interface.json` は repository-local の discovery fact です。stable repository identity と Runtime capability
だけを記録し、Agent prompt、provider install、authorization、global MCP setting にはなりません。

`capabilities` 配列は、この Runtime が公開する command surface の完全で安定した registry です。これは「発見できる interface」を示すだけで、repository が検証済み・認可済み、または evidence を持つことを意味しません。attach/inspect、compatibility と migration plan/apply、profile confirm/propose、preflight/gate/verify、Work Item scaffold/lifecycle/Outcome/recovery/finalization/parallel slot、evidence/audit、capability lookup、knowledge、Agent adapter、MCP、diagnostics を含みます。Agent は最初に manifest を読み、その後 `ai-cockpit --help`（対象 subcommand の `--help` を含む）または MCP `initialize` → `tools/list` で正確な引数と schema を確認してください。列挙された capability は明示的な `--repo`、preflight、人による review、evidence 要件、lifecycle gate を迂回しません。

### Runtime upgrade と repository migration

Runtime upgrade と repository migration は別の操作です。互換性のある Runtime upgrade は `.ai/` を
書き換えず、global な current repository も作りません。まず明示した repository と installed Runtime
の互換性を確認します。

```bash
ai-cockpit compatibility --repo /path/to/repository
ai-cockpit migrate plan --repo /path/to/repository
```

結果が `MIGRATION_REQUIRED` なら plan を確認してから明示的に承認します。

```bash
ai-cockpit migrate apply --repo /path/to/repository --approved
```

Migration receipt は source/target schema、前後 digest、Runtime version、Runtime digest を記録します。
変更するのは versioned protocol file と migration record だけで、archive Work Item、evidence、decision、
knowledge は byte-for-byte の履歴として保持します。`INCOMPATIBLE` は書き込み前に停止し、その schema を
理解する Runtime が必要です。

新しい Runtime で repository を開くと、`migrate plan` と `status` は
`historicalFinalization` inventory も返します。有効な close binding を持つ旧 receipt は
`historical_verified`、assurance は `historical_low` として投影され、pending または読めない
predecessor は `recovery_required`/`invalid` のままです。明示的な recovery または完全な
direct-merge `finalize` の前に read-only の `work-item finalize-recovery-plan` で事実を確認します。
履歴 bytes は書き換えられず、historical status は新しい Work Item を authorize しません。

attached protocol file が揃っている場合、stateful な governance operation（`preflight`、Work Item の
作成/lifecycle、`verify`、knowledge/profile の書き込み、Agent adapter の書き込み、governed MCP call）は
`COMPATIBLE` でなければ実行できません。`MIGRATION_REQUIRED` または `INCOMPATIBLE` なら新しい record や
evidence を作る前に停止します。compatibility、migration plan、observe、status、doctor などの read-only
diagnostic は利用でき、次の安全な操作を確認できます。

archive 後に reviewed Contract が正当に修正された場合、`work-item revalidate-archived` は append-only の
`contract_amendment_revalidation` successor を作成します。現在の archive/Contract を bind しつつ歴史
evidence bytes を保持し、predecessor は successor が独立して verification、finalization、human close を
完了するまで pending のままです。invalid な歴史 evidence は現在の結論へ昇格できません。

### Agent を明示的に接続する

`attach` は repository fact だけを作成し、`AGENTS.md`、`CLAUDE.md`、`GEMINI.md`、`.cursor/`、
home directory の設定は変更しません。Agent host にこの repository を発見させる場合は provider を明示します。

```bash
ai-cockpit agent list --repo /path/to/repository
ai-cockpit agent install --repo /path/to/repository --provider codex
ai-cockpit agent doctor --repo /path/to/repository --json
```

Adapter が書き込むのは選択した repository surface の marker 付き section と
`.ai/adapters/<provider>.json` だけで、無関係な bytes は保持します。`doctor` は現在の fact から
`UNATTACHED`、`DISCOVERY_AVAILABLE`、`VERIFIED`、`DEGRADED`、`CONFLICT` を導出し、prompt を governance authority にしません。
managed section が変更・重複・不明確な場合、`repair` と `detach` は上書きせず拒否します。

```bash
ai-cockpit agent repair --repo /path/to/repository --provider codex
ai-cockpit agent detach --repo /path/to/repository --provider codex
```

Discovery、adapter install、connection、verification、compliance は別の state です。MCP は optional であり、
CLI は MCP なしでも使用できます。これらの command は provider の global configuration を変更しません。

managed section は Agent を `.ai/README.md` に案内します。ここが repository-local の canonical な
利用 handoff であり、すべての repository-bound command に明示的な `--repo` を要求し、governed
lifecycle を示します。provider authorization や global MCP endpoint は設定しません。

### Readiness を診断する

```bash
ai-cockpit doctor --repo /path/to/repository
```

Doctor は runtime version/digest、protocol state、repository identity、action 可能な問題を報告します。
一般的な security scanner ではなく、external identity、provider、branch、production control の充足も主張しません。

Enterprise adopter は [Enterprise governance boundary](security/enterprise-governance.ja.md) も参照してください。
assurance level、policy precedence、delegated evidence、sensitive data persistence、retention、external audit
export の境界を説明します。
