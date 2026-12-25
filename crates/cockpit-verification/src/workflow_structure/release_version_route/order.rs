macro_rules! release_version_route_ordered {
    ($source:expr, $post:expr) => {{
        let source = $source;
        let post = $post;
        source[0] < source[1]
            && source[1] < source[2]
            && post[0] < post[1]
            && post[1] < post[2]
            && post[2] < post[3]
            && post[3] < post[4]
    }};
}

pub(crate) use release_version_route_ordered;

macro_rules! source_checkout_precedes_stage {
    ($checkout:expr, $stage:expr) => {
        $checkout < $stage
    };
}

pub(crate) use source_checkout_precedes_stage;

macro_rules! version_restore_ordered {
    ($build:expr, $restore:expr, $verify:expr) => {
        $build < $restore && $restore < $verify
    };
}

pub(crate) use version_restore_ordered;
