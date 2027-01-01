macro_rules! executable_link_admitted {
    ($declared_inside:expr, $target_inside:expr, $target_installed:expr $(,)?) => {
        $declared_inside == $target_inside || ($declared_inside && $target_installed)
    };
}

pub(crate) use executable_link_admitted;
