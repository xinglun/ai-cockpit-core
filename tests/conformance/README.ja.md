---
author: Ray
title: "Conformance harness"
description: "共通の適合性チェックの実行方法と結果の読み方を説明します。"
audience: [contributor, reviewer]
status: current
authority: navigation
verificationGate: docs_acceptance
---

# Conformance harness

コミット済みの offline semantic test は合成 fixture を使い、外部 reference runtime を取得・実行しません。このクリーンなソースコピーには、過去の source 固有 inventory と reference corpus を含めていません。したがって、ファイル単位比較の repository gate は、許可された非会社 corpus が別途レビュー・設定されるまで fail-closed です。このコピーは過去の V1 parity や coverage を主張しません。

portable な offline semantic fixture は次で実行できます。

```bash
cargo test -p cockpit-core --test conformance -- --test-threads=1
```

optional executable oracle はこのコピーでは未設定で、hosted CI の依存ではありません。
