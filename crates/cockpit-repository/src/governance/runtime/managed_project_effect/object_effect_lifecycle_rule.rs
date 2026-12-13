macro_rules! object_effect_step {
    ($fresh_claim:expr, $terminal:expr) => {{
        match $terminal {
            Some(known) => ObjectEffectStep::Return(known),
            None if $fresh_claim => ObjectEffectStep::Invoke,
            None => ObjectEffectStep::Reconcile,
        }
    }};
}

pub(crate) use object_effect_step;
