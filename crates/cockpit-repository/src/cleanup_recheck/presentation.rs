use serde::Serialize;

use super::{LocalObservationReason, LocalScanReason};

#[derive(Debug, Serialize)]
pub(super) struct CleanupReasonText {
    en: &'static str,
    ja: &'static str,
    zh: &'static str,
}

fn text(en: &'static str, ja: &'static str, zh: &'static str) -> CleanupReasonText {
    CleanupReasonText { en, ja, zh }
}

impl LocalScanReason {
    pub(super) fn text(&self) -> CleanupReasonText {
        match self {
            Self::AnotherCleanupScanOwnsTheLock => text(
                "Another cleanup check is running. This work item can continue.",
                "別の整理確認が実行中です。この作業項目は続行できます。",
                "另一个清理检查在运行，当前工作项可以继续。",
            ),
            Self::CleanupObservationBudgetExhausted => text(
                "The cleanup check timed out. No unconfirmed resource was treated as removed. This work item can continue.",
                "整理確認が時間切れになりました。未確認のリソースは除去済みとみなしていません。この作業項目は続行できます。",
                "清理检查超时，未确认的资源没有算作已移除。当前工作项可以继续。",
            ),
            Self::CandidateObservationDeferred => text(
                "Some older items could not be checked or were busy. This work item can continue.",
                "確認できない、または処理中の過去の作業項目があります。この作業項目は続行できます。",
                "有些旧工作项未能检查或正在被占用，当前工作项可以继续。",
            ),
            Self::CleanupScanCouldNotReadRepository => text(
                "Cleanup could not read the repository state. No unconfirmed resource was treated as removed. This work item can continue.",
                "整理に必要なリポジトリ状態を読み取れませんでした。未確認のリソースは除去済みとみなしていません。この作業項目は続行できます。",
                "清理检查无法读取仓库状态，未确认的资源没有算作已移除。当前工作项可以继续。",
            ),
        }
    }
}

impl LocalObservationReason {
    pub(super) fn text(&self) -> CleanupReasonText {
        match self {
            Self::AwaitingRetainedReceipt => text(
                "The original retained-resource receipt is missing. Keep the resources and continue independent work.",
                "元のリソース保持レシートがありません。リソースを残して独立した作業を続けてください。",
                "缺少原工作项的资源保留回执。保留资源，无关工作可以继续。",
            ),
            Self::LocalBindingBlocked | Self::OrdinaryCleanupIdentityUnconfirmed => text(
                "The original resource identity could not be confirmed. Nothing was removed or marked complete.",
                "元のリソースを特定できませんでした。削除も完了記録も行っていません。",
                "无法确认原资源的身份，没有删除，也没有记为清理完成。",
            ),
            Self::OrdinaryCleanupOriginalAuthorityUnavailable => text(
                "The original work item does not currently authorize recording this cleanup. No completion was recorded.",
                "元の作業項目に現在有効な整理記録権限がありません。完了は記録していません。",
                "原工作项当前没有清理记账授权，未记录清理完成。",
            ),
            Self::OrdinaryCleanupCloseoutUnconfirmed => text(
                "The exact original close has not been confirmed on the development base. No completion was recorded.",
                "開発基準に元のクローズが到達したことを確認できません。完了は記録していません。",
                "尚未确认原关闭记录到达开发基线，未记录清理完成。",
            ),
            Self::OrdinaryCleanupResourcesStillPresent => text(
                "At least one bound local resource still exists. Nothing was removed or marked complete.",
                "紐づいたローカルリソースが少なくとも一つ残っています。削除も完了記録も行っていません。",
                "至少一个绑定的本地资源仍存在，没有删除，也没有记为清理完成。",
            ),
            Self::OrdinaryCleanupWriterBusy => text(
                "The original work item is busy. Its cleanup was not recorded; continue independent work.",
                "元の作業項目が処理中です。整理を記録せず、独立した作業を続けます。",
                "原工作项正在被占用，未写清理回执，无关工作可以继续。",
            ),
            Self::OrdinaryCleanupReceiptNotRecorded => text(
                "Cleanup could not record a verifiable receipt. No completion was reported; this work item can continue.",
                "検証可能な整理レシートを記録できませんでした。完了は報告していません。この作業項目は続行できます。",
                "未能写入可验证的清理回执，没有报告清理完成。当前工作项可以继续。",
            ),
            Self::OrdinaryCleanupObservationBudgetExhausted => {
                LocalScanReason::CleanupObservationBudgetExhausted.text()
            }
        }
    }
}
