macro_rules! hosted_review_ascii_fold {
    ($byte:expr) => {{
        let byte = $byte;
        if matches!(byte, b'A'..=b'Z') {
            byte + 32u8
        } else {
            byte
        }
    }};
}

macro_rules! hosted_review_same_project {
    ($left_provider:expr, $left_origin:expr, $left_project:expr,
     $right_provider:expr, $right_origin:expr, $right_project:expr, $ascii_equal:path, $exact_equal:path) => {{
        let left_provider = $left_provider;
        let right_provider = $right_provider;
        let left_origin = $left_origin;
        let right_origin = $right_origin;
        let left_project = $left_project;
        let right_project = $right_project;
        match (left_provider, right_provider) {
            (ReviewProvider::Github, ReviewProvider::Github) => {
                $exact_equal(left_origin, right_origin) && $ascii_equal(left_project, right_project)
            }
            (ReviewProvider::Gitlab, ReviewProvider::Gitlab) => {
                $exact_equal(left_origin, right_origin) && $exact_equal(left_project, right_project)
            }
            _ => false,
        }
    }};
}

pub(super) use {hosted_review_ascii_fold, hosted_review_same_project};
