---
author: AI Cockpit maintainers
title: "最終置換 acceptance"
description: "Rust Runtime が reference runtime を置き換えることを証明する再現可能な境界。"
audience:
  - adopter
  - maintainer
  - reviewer
status: current
authority: canonical
lastVerifiedBy: documentation-acceptance
capabilityClaims:
  - final_replacement_acceptance
---

ソースチェックアウトで検証対象の Runtime ではなく受け入れツールをビルドし、
ソースと対象リポジトリを指定します。

```sh
cargo build --locked --offline -p cockpit-verification --bin cockpit-final-replacement-acceptance
target/debug/cockpit-final-replacement-acceptance --source . --repo <repository>
```

監査可能な結果の出力先はソース配下の `target/final-replacement-acceptance` です。
インストール済み Runtime を明示する場合は `--runtime <binary>` を使います。インストール済み Runtime の version と
binary digest、repository identity、各 gate の結果、`acceptance.json`、`SHA256SUMS` を記録します。

gate は offline semantic conformance、adversarial negative corpus、performance regression、
release workflow policy、人向け Outcome、合成 local-source policy test、runtime 実装を
コピーしていないことを示す tracked-path 検査です。

このクリーンなソースコピーには外部 source corpus や比較 oracle を設定していません。
したがって、過去の source parity は主張しません。緑の receipt はこの acceptance boundary
だけを示し、merge や publish を承認するものではありません。
