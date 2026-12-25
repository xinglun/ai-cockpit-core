#[path = "../../src/lower_hex_rule.rs"]
mod lower_hex_rule;
use lower_hex_rule::{lower_hex_byte, lower_hex_scan, lower_hex_width_scan};
use vstd::prelude::*;

verus! {
    spec fn hex_spec(byte: u8) -> bool {
        (48 <= byte <= 57) || (97 <= byte <= 102)
    }

    spec fn accepts_width(bytes: Seq<u8>, widths: Seq<usize>) -> bool {
        (exists|i: int| 0 <= i < widths.len() && widths[i] == bytes.len())
        && forall|i: int| 0 <= i < bytes.len() ==> hex_spec(#[trigger] bytes[i])
    }

    fn ascii_hex(byte: u8) -> (ok: bool)
        ensures ok == hex_spec(byte)
    {
        lower_hex_byte!(byte)
    }

    fn all_lower_hex_from(bytes: &[u8], start: usize) -> (ok: bool)
        requires start <= bytes.len()
        ensures ok == (forall|i:int| start <= i < bytes@.len() ==> hex_spec(#[trigger] bytes@[i]))
    {
        lower_hex_scan!(verus_exec_expr, bytes, start, index, [
            invariant start <= index <= bytes@.len(),
                forall|j:int| start <= j < index ==> hex_spec(#[trigger] bytes@[j])
            decreases bytes.len() - index
        ])
    }

    fn has_width_bytes(bytes: &[u8], widths: &[usize]) -> (ok: bool)
        ensures ok == accepts_width(bytes@, widths@)
    {
        lower_hex_width_scan!(verus_exec_expr, bytes, widths, index, [
            invariant index <= widths@.len(),
                forall|j:int| 0 <= j < index ==> #[trigger] widths@[j] != bytes@.len()
            decreases widths.len() - index
        ])
    }

    #[cfg(cockpit_verus_negative)]
    fn reject_wrong_width() {
        let ok = has_width_bytes(&[b'f'], &[2]);
        assert(ok);
    }

    #[cfg(cockpit_verus_negative_lower_hex_case)]
    fn reject_uppercase() {
        let ok = ascii_hex(65u8);
        assert(ok);
    }

    #[cfg(cockpit_verus_negative_lower_hex_payload)]
    fn reject_non_ascii_payload() {
        let ok = has_width_bytes(&[195u8], &[1]);
        assert(ok);
    }
}
