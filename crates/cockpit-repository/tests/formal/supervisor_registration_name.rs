use vstd::prelude::*;

#[path = "../../src/collaboration/composition_supervision/supervisor_registration_name_rule.rs"]
mod rule;

use rule::portable_supervisor_digest_byte;

verus! {
    spec fn digest_byte(byte: u8) -> bool {
        (b'0' <= byte && byte <= b'9')
        || (b'a' <= byte && byte <= b'f')
        || byte == b's' || byte == b'h' || byte == b':'
    }

    fn portable_digest_byte(byte: u8) -> (encoded: u8)
        requires digest_byte(byte),
        ensures
            (b'0' <= encoded && encoded <= b'9')
            || (b'a' <= encoded && encoded <= b'z')
            || encoded == b'-',
            (encoded == b'-') <==> (byte == b':'),
            byte != b':' ==> encoded == byte,
    {
        portable_supervisor_digest_byte!(byte)
    }

    fn portable_encoding_does_not_merge_digest_bytes(left: u8, right: u8)
        requires digest_byte(left), digest_byte(right),
    {
        let encoded_left = portable_digest_byte(left);
        let encoded_right = portable_digest_byte(right);
        proof {
            assert((encoded_left == encoded_right) <==> (left == right));
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn colon_can_remain_in_registration_name() {
        let encoded = portable_digest_byte(b':');
        proof {
            assert(encoded == b':');
        }
    }
}

fn main() {}
