macro_rules! legacy_extension_record_admission {
    ($fresh:expr, $sidecar:expr, $transition:expr) => {{
        let sidecar = $sidecar;
        let transition = $transition;
        let fresh = $fresh;
        (
            sidecar && transition,
            if fresh {
                !sidecar && !transition
            } else {
                sidecar != transition
            },
        )
    }};
}

pub(super) use legacy_extension_record_admission;
