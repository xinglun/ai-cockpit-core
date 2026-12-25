macro_rules! retained_generation_binding {
    ($existing_binding:expr, $before:expr => $observed:expr,
        $left:ident, $right:ident => $exact:expr) => {{
        $existing_binding && {
            let $left = $before;
            let $right = $observed;
            $exact
        }
    }};
    ($existing_binding:expr, $before:expr => $observed:expr) => {
        retained_generation_binding!(
            $existing_binding, $before => $observed, left, right => left == right
        )
    };
    ($existing_binding:expr, $exact_policy:expr) => {
        $existing_binding && $exact_policy
    };
}

pub(crate) use retained_generation_binding;

#[cfg(test)]
mod tests {
    use super::super::Binding;

    #[test]
    fn retention_binding_compares_full_digest_byte_length_and_presence() {
        let before = Some(Binding::of(b"retention-A"));
        let same = Some(Binding::of(b"retention-A"));
        let foreign_digest = Some(Binding::of(b"retention-B"));
        let different_length = Some(Binding {
            bytes: before.as_ref().unwrap().bytes + 1,
            digest: before.as_ref().unwrap().digest.clone(),
        });
        assert!(retained_generation_binding!(true, &before => &same));
        assert!(!retained_generation_binding!(false, &before => &same));
        assert!(!retained_generation_binding!(true, &before => &foreign_digest));
        assert!(!retained_generation_binding!(true, &before => &different_length));
        assert!(!retained_generation_binding!(true, &before => &None));
        assert!(retained_generation_binding!(true, &None::<Binding> => &None));
    }
}
