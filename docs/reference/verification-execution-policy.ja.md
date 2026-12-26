---
author: Ray
title: Verification execution cache policy
description: Cargo 検証の cache を再利用可能かつ制御可能に保つ。
audience: [adopter, contributor, maintainer]
status: current
authority: explicit-user-authorization
verificationGate: docs_acceptance
---

# Verification execution cache policy

Runtime は Cargo verification command の child process を起動する前に実行環境を解決します。

- `CARGO_INCREMENTAL=0` を設定し、bounded verification で価値の低い incremental artifact を無効にします。
- 呼び出し元が明示的な `CARGO_TARGET_DIR` を指定した場合はそれを保持します（release/adopter acceptance は isolated `CARGO_HOME` 配下を指定します）。未指定の場合は `$HOME/.cache/ai-cockpit-verify-target`（またはプラットフォームの同等の場所）配下に、正規化したチェックアウトごとの別ディレクトリを使います。同じチェックアウト内では成果物を再利用できますが、リンクされたワークツリー間で共有するのはキャッシュの親ディレクトリだけです。
- Cargo 以外の command は宣言された environment を変更しません。

この policy は shell の慣習ではなく Runtime execution boundary です。effective environment は verification observation identity に含まれるため、policy または toolchain の変更が無関係な receipt を暗黙に再利用することはありません。planning は child process 起動前に完了します。

リポジトリ内の `target` は既定の検証先ではありません。キャッシュを整理する場合は、実効ターゲットディレクトリを確認し、利用中の `cargo` または `rustc` プロセスがないことを確かめてください。`cargo clean` は日常の検証後処理に使いません。

この policy は cache の場所だけを制御し、verification、authorization、merge、release、human approval の status を付与しません。

## リンク経由で参照するプログラム

verification identity には、参照に使った名前だけでなく実際に実行されるファイルも記録します。そのためリンク先を変更すると再検証が必要です。

リンクがプログラムをリポジトリ境界の向こうへ運ぶことは認めません。

- リポジトリ外の名前がリポジトリ内の内容を指す場合は拒否します。
- リポジトリ内のパスが外を指す場合は、利用者自身の `PATH`（リポジトリ内の項目を除く）が同じファイルをすでに提供しているときだけ受け付けます。仮想環境のインタプリタはこれに当たります。

identity を確認できないリンクのプログラムは、名前のまま実行せず `verification_executable_link_unconfirmed` または `verification_executable_identity_unavailable` で拒否します。インストール済みの名前で宣言するか、実行されるファイルと境界の同じ側にあるパスで宣言してください。
