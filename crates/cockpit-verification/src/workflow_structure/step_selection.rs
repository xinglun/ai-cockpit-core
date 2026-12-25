use super::Node;
use std::{borrow::Cow, collections::BTreeMap};
type Fields<'a> = BTreeMap<Cow<'a, str>, Node<'a>>;

pub(super) fn unique_step<'tree, 'source>(
    steps: &'tree [Node<'source>],
    mut matches: impl FnMut(&Fields<'source>) -> Result<bool, String>,
    missing: impl FnOnce() -> String,
    duplicate: impl FnOnce() -> String,
) -> Result<(usize, &'tree Fields<'source>), String> {
    let mut found = None;
    for (index, step) in steps.iter().enumerate() {
        let fields = step.map()?;
        if matches(fields)? && found.replace((index, fields)).is_some() {
            return Err(duplicate());
        }
    }
    found.ok_or_else(missing)
}
