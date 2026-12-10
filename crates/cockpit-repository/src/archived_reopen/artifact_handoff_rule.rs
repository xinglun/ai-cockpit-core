macro_rules! historical_artifact_reusable {
    ($same_work_item:expr, $same_operation:expr, $same_content:expr) => {
        $same_work_item && $same_operation && $same_content
    };
}

pub(crate) use historical_artifact_reusable;
