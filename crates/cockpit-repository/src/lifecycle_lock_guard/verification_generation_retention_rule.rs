macro_rules! retained_generation_binding {
    ($existing_binding:expr, $exact_policy:expr) => {
        $existing_binding && $exact_policy
    };
}

pub(crate) use retained_generation_binding;
