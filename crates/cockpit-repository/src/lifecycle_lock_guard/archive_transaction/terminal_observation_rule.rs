macro_rules! may_observe_terminal_archive {
    ($no_pending:expr, $stable_terminal:expr, $expected_retirement:expr => $retirement_receipt:expr) => {
        may_observe_terminal_archive!(
            $no_pending,
            $stable_terminal,
            $expected_retirement == $retirement_receipt.is_some()
        )
    };
    ($no_pending:expr, $stable_terminal:expr, $exact_receipt_kind:expr) => {
        $no_pending && $stable_terminal && $exact_receipt_kind
    };
}
pub(crate) use may_observe_terminal_archive;

#[cfg(test)]
mod tests {
    use cockpit_core::Digest;

    #[test]
    fn terminal_archive_requires_exact_receipt_kind_and_native_stability() {
        let receipt = Some(Digest::sha256_bytes(b"retirement receipt"));
        let absent: Option<Digest> = None;
        assert!(super::may_observe_terminal_archive!(true, true, true => receipt));
        assert!(super::may_observe_terminal_archive!(true, true, false => absent));
        assert!(!super::may_observe_terminal_archive!(true, true, true => absent));
        assert!(!super::may_observe_terminal_archive!(true, true, false => receipt));
        assert!(!super::may_observe_terminal_archive!(false, true, true => receipt));
        assert!(!super::may_observe_terminal_archive!(true, false, true => receipt));
        assert!(!super::may_observe_terminal_archive!(false, true, false => absent));
        assert!(!super::may_observe_terminal_archive!(true, false, false => absent));
    }
}
