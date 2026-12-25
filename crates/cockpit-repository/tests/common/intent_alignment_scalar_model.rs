macro_rules! intent_scalar_whitespace_model {
    ($ch:expr) => {{
        let c = $ch as u32;
        matches!(c, 9..=13 | 32 | 133 | 160 | 5760 | 8192..=8202 | 8232 | 8233 | 8239 | 8287 | 12288)
    }};
}
pub(crate) use intent_scalar_whitespace_model;
