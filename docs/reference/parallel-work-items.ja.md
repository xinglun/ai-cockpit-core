# Parallel Work Item の境界

同じ Git リポジトリで接続済みのリンク作業ツリーは枠数を共有し、実際の保持者の記録済み範囲と照合します。解放は元の作業ツリーと一致する lease ID で実行します。旧チェックアウト内のリースは移行・削除しません。保持者を確認できない場合は記録を保全し、元の作業ツリーと証跡を復元してから再試行します。別の Git リポジトリの枠は独立しています。

移行後に枠を使用する前に、同じリポジトリの旧 Runtime を停止してください。旧版は共有ロックを使用せず、リポジトリスキーマが同じなら互換性検査を通過するため、混在時の枠数は保証されません。不明な旧占有は自動回収しません。

並列実行は Contract が明示的に許可した場合だけ行います。`work-item boundary --repo <path> --id <id> --file <boundary.json>`
で任意の `concurrencyBoundary` を設定できます。そこには `implementationPaths`、`generatedEvidencePaths`、
`verificationOutputPaths`、`serializedProjectionPaths`、`reason`、`schemaVersion`、`maxWorkers` を含めます。
既存の intelligence sidecar は depends/conflicts/parallelizable を宣言する投影として残り、Contract の境界と
sidecar の両方を満たす必要があります。欠落、壊れた JSON、絶対/親パス、判定できない glob は保守的に serialize
され、slot の取得を fail closed にします。`maxWorkers` は repository-local slot の容量であり、単一の
`verify --workers` とは別の値です。

`work-item slot acquire|release|list --repo <path>` で Git 共通ディレクトリにある lease を管理します。lease は
repositoryId、workItemId、slot、leaseId を持ち、自動 expiry はありません。repository 間で状態を共有せず、MCP の
`work_item_parallel` も `inspect`、`acquire`、`release`、`list` を同じ境界で提供します。

slot 記録が隔離された場合も、CLI/MCP の `inspect` は確認済みの記録を表示し、
`parallelSlotInventory.status` を `quarantined` とします。不完全な一覧は取得・
アーカイブを許可しません。破損記録を保持し、検証済みの元の lease 証拠を復元してから再試行してください。

slot の取得時は現在の保持者と改めて比較します。待機中で lease を持たない Work Item は無関係な作業を止めません。
依存先の完了はアーカイブと承認済みの Close の厳密な結合で確認し、依存先の権限を引き継ぎません。
保持中に Scope を変更するときは対象作業を停止し、元の leaseId で解放してから同じ Work Item を修正します。
既に統制に結合された並列境界は正式な Contract amendment で修正し、境界を再確認して slot を取得します。

保護された Work Item が slot を取得するには、その Work Item の有効な
`reserve_parallel_slot` 承認と当該リクエストの正確な caller が必要です。
slot は割当であり、ソース変更や他の Work Item の権限を許可しません。
撤回後は新規取得できませんが既存の lease は保持され、元の ID で解放できます。
取得・宣言から保留中の発行を補修しません。同じ Work Item を確認し、
現行権限で元の検証記録または finish の復旧入口を使ってください。
