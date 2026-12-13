macro_rules! has_exact_destination_shape {
    ($uses_destination:expr, $has_destination:expr) => {
        $uses_destination == $has_destination
    };
}

pub(crate) use has_exact_destination_shape;
