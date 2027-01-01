mod rule;

#[must_use]
pub fn executable_link_admitted(
    declared_inside: bool,
    target_inside: bool,
    target_installed: bool,
) -> bool {
    rule::executable_link_admitted!(declared_inside, target_inside, target_installed)
}
