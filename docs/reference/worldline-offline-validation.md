---
author: Ray
title: "Worldline 初期オフライン検証の実装境界"
description: "Worldline v0.6 の局所実装、既存入口との接続点、および未検証の保証を記録する。"
audience: [contributor, maintainer]
status: experimental
authority: design
verificationGate: docs_acceptance
---

# Worldline 初期オフライン検証の実装境界

この実験は Worldline 詳細設計 v0.6 の初期オフライン対象だけを扱う。専用の合成 Git リポジトリ、文書 `document.md` 一つ、候補 `a` と `b`、専用 `refs/worldline/offline/` 配下の ref 一つを対象とする。遠隔推論、外部資格情報、push、実業務データは扱わない。

## 既存入口との照合

| 論理接点 | 現在確認した実入口 | 実験で必要な追加接続 |
| --- | --- | --- |
| A：WI 開工 | `ai-cockpit start --prepare` が Contract、preflight、checkpoint を記録する。MCP の `work_item_start` も同じ WI 開工を公開する。 | 承認済み Contract と有効規則から許可入力・基点・予算・保証を確定し、準備状態を正準 WI に結合する。現在の局所ライブラリはこの接続を実装していない。 |
| B：実効果 | 既存の `run_audited_git_effect` と `dispatch_trusted_git_effect` は受審査 Git 効果の評価・監査・独立受領照合を提供する。CLI/MCP の一般的な `project_rule_submit` は規則公開専用である。 | Worldline の同一操作に認可・入力・候補・実差分・専用 ref・予算を結合し、既存の Core 判定を経てから効果を実行する。現在の局所ライブラリはこの接続を実装していない。 |
| Outcome | 既存の `work-item outcome` と MCP `work_item_outcome` が正準 WI Outcome を返す。 | ローカル適用、未適用、照合不能と人の介入要否を正準 Outcome に載せる。現在の局所ライブラリの `Decision` は正準 Outcome ではない。 |

## 現時点の局所コード

`cockpit-worldline` は合成 fixture 用の状態機械である。候補を別ディレクトリに置き、WI・承認参照・Contract／規則版・Agent・操作 ID・分岐・基点・対象・文書ハッシュを束縛する。実際の適用時に文書を再ハッシュし、Git object を index や作業ツリーを使わず作成して、旧値付き `git update-ref` で専用 ref を更新する。開始記録を先に永続化し、再起動時は記録した新旧オブジェクト ID と ref を照合する。結果不明を成功へ変換しない。

局所 API の `approval`、`rule_digest`、`revoked` は呼出側が渡す値であり、発行主体と現行規則を独立に確認していない。候補ディレクトリと台帳は同じホストから到達可能で、二つのディレクトリは物理的な隔離を証明しない。Git の到達可能な他の入口や外部通信も遮断していない。したがって、この状態機械の単体テストだけで「Worldline 接入完了」や「強制保護済み」と表示してはならない。

## 接続前に必要な回帰

1. 実 WI の承認・規則・Scope から準備した入力だけを Worldline に渡し、準備中の失効と重複開工を原生入口で止める。
2. Core の実行時判定を同一操作に適用し、二つの個別に正当な操作から認可、入力、候補、対象を交差させても効果と課金がともにゼロであることを確認する。
3. 書込前、書込後かつ受領前、受領後かつ Outcome 前の各中断を、実入口と再起動を通して検証する。別 WI は待たせない。
4. 未選択 WI の CLI/MCP/IPC と正準 Outcome を回帰し、対応した入口だけを対応済みとして公表する。
5. 原生 Gate に実入口の成功・拒否・中断試験を登録し、同じソース決定を参照する Verus の正例・負例を登録して実行する。

この実験分岐は `main`、2.0.0、Release および PR #2 の進行条件ではない。
