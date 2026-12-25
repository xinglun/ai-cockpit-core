use cockpit_core::Digest;

#[derive(Debug, PartialEq, Eq)]
pub struct MissingPublicRecoveryBinding(pub &'static str);

pub fn recover_from_visible_binding<'a, T>(
    expected_field: &'static str,
    visible_values: impl IntoIterator<Item = &'a str>,
    apply: impl FnOnce(&Digest) -> T,
) -> Result<T, MissingPublicRecoveryBinding> {
    let mut values = visible_values.into_iter();
    let missing = || MissingPublicRecoveryBinding(expected_field);
    let binding = values
        .next()
        .ok_or_else(missing)?
        .parse()
        .map_err(|_| missing())?;
    if values.next().is_some() {
        return Err(missing());
    }
    Ok(apply(&binding))
}
