//! Whether the file that would run is within the scope its name was declared in.

mod rule;

/// `declared_inside` is where the program was named, `target_inside` is where
/// the file that would run lives, both relative to the repository.
/// `target_installed` says the operator's own `PATH` offers that same file.
#[must_use]
pub fn executable_link_admitted(
    declared_inside: bool,
    target_inside: bool,
    target_installed: bool,
) -> bool {
    rule::executable_link_admitted!(declared_inside, target_inside, target_installed)
}
