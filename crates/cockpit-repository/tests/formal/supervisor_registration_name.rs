use vstd::prelude::*;

#[path = "../../src/collaboration/composition_supervision/supervisor_registration_name_rule.rs"]
mod rule;

use rule::{portable_supervisor_digest_byte, portable_supervisor_digest_loop};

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

    spec fn portable_byte_value(byte:u8)->u8 {
        if byte==b':' { b'-' } else { byte }
    }

    spec fn portable_ascii_byte(byte:u8)->bool {
        (b'0'<=byte && byte<=b'9') || (b'a'<=byte && byte<=b'z') || byte==b'-'
    }

    spec fn digest_byte_sequence(bytes:Seq<u8>)->bool {
        forall|i:int| 0<=i<bytes.len() ==> digest_byte(#[trigger] bytes[i])
    }

    spec fn portable_sequence_spec(bytes:Seq<u8>,encoded:Seq<u8>)->bool {
        encoded.len()==bytes.len() && forall|i:int| 0<=i<bytes.len() ==>
            #[trigger] encoded[i]==portable_byte_value(bytes[i])
    }

    fn portable_identity_byte(byte:u8)->(value:u8)
        ensures value==byte
    { byte }

    fn portable_digest_bytes(bytes:&[u8])->(encoded:Vec<u8>)
        requires digest_byte_sequence(bytes@),
        ensures portable_sequence_spec(bytes@,encoded@),
            forall|i:int| 0<=i<encoded@.len() ==> portable_ascii_byte(#[trigger] encoded@[i]),
    {
        let mut output=Vec::<u8>::new();
        portable_supervisor_digest_loop!(verus_exec_expr,bytes,output,index,portable_identity_byte,[
            invariant index<=bytes@.len(), output@.len()==index,
                digest_byte_sequence(bytes@),
                forall|i:int| 0<=i<index ==> #[trigger] output@[i]==portable_byte_value(bytes@[i]),
                forall|i:int| 0<=i<index ==> portable_ascii_byte(#[trigger] output@[i]),
            decreases bytes.len()-index
        ])
    }

    proof fn byte_value_is_injective(left:u8,right:u8)
        requires digest_byte(left),digest_byte(right),
        ensures (portable_byte_value(left)==portable_byte_value(right)) <==> left==right
    {}

    proof fn portable_sequence_injective(left:Seq<u8>,right:Seq<u8>,a:Seq<u8>,b:Seq<u8>)
        requires digest_byte_sequence(left), digest_byte_sequence(right),
            portable_sequence_spec(left,a),portable_sequence_spec(right,b),
        ensures (a==b) <==> (left==right)
    {
        if a==b {
            assert(left.len()==right.len());
            assert forall|i:int| 0<=i<left.len() implies #[trigger] left[i]==right[i] by {
                byte_value_is_injective(left[i],right[i]);
                assert(a[i]==b[i]);
            }
            assert(left =~= right);
        }
        if left==right {
            assert(a.len()==b.len());
            assert forall|i:int| 0<=i<a.len() implies #[trigger] a[i]==b[i] by {}
            assert(a =~= b);
        }
    }

    fn portable_encoding_does_not_merge_digest_sequences(left:&[u8],right:&[u8])
        requires digest_byte_sequence(left@),digest_byte_sequence(right@),
    {
        let a=portable_digest_bytes(left);
        let b=portable_digest_bytes(right);
        proof {
            portable_sequence_injective(left@,right@,a@,b@);
            assert((a@==b@) <==> left@==right@);
        }
    }

    spec fn lower_hex_digest_byte(byte:u8)->bool {
        (b'0'<=byte && byte<=b'9') || (b'a'<=byte && byte<=b'f')
    }

    spec fn canonical_sha256_digest(bytes:Seq<u8>)->bool {
        bytes.len()==71 && bytes[0]==b's' && bytes[1]==b'h' && bytes[2]==b'a'
        && bytes[3]==b'2' && bytes[4]==b'5' && bytes[5]==b'6' && bytes[6]==b':'
        && forall|i:int| 7<=i<71 ==> lower_hex_digest_byte(#[trigger] bytes[i])
    }

    fn canonical_sha256_portable_stem(bytes:&[u8])->(out:Vec<u8>)
        requires canonical_sha256_digest(bytes@),
        ensures out@.len()==71 && out@[0]==b's' && out@[1]==b'h' && out@[2]==b'a'
            && out@[3]==b'2' && out@[4]==b'5' && out@[5]==b'6' && out@[6]==b'-',
            forall|i:int| 7<=i<71 ==> #[trigger] out@[i]==bytes@[i] && lower_hex_digest_byte(out@[i]),
    {
        proof {
            assert forall|i:int| 0<=i<bytes@.len() implies digest_byte(#[trigger] bytes@[i]) by {
                if i<7 { assert(i==0 || i==1 || i==2 || i==3 || i==4 || i==5 || i==6); }
            }
            assert(digest_byte_sequence(bytes@));
        }
        let out=portable_digest_bytes(bytes);
        proof {
            assert forall|i:int| 7<=i<71 implies #[trigger] out@[i]==bytes@[i] && lower_hex_digest_byte(out@[i]) by {
                assert(lower_hex_digest_byte(bytes@[i]));
            }
        }
        out
    }

    fn portable_sequence_concrete_example() {
        let sample=[b's',b'h',b'a',b'2',b'5',b'6',b':',b'0',b'a',b'f'];
        proof {
            assert forall|i:int| 0<=i<sample@.len() implies digest_byte(#[trigger] sample@[i]) by {
                assert(i==0 || i==1 || i==2 || i==3 || i==4 || i==5 || i==6 || i==7 || i==8 || i==9);
            }
        }
        let encoded=portable_digest_bytes(&sample);
        proof { assert(encoded@[6]==b'-' && encoded@[7]==b'0' && encoded@[9]==b'f'); }
    }

    #[cfg(cockpit_verus_negative_supervisor_sequence_collision)]
    fn different_digest_sequences_cannot_encode_equal() {
        let a=[b'a',b':',b'f'];
        let b=[b'a',b'h',b'f'];
        proof {
            assert forall|i:int| 0<=i<a@.len() implies digest_byte(#[trigger] a@[i]) by { assert(i==0 || i==1 || i==2); }
            assert forall|i:int| 0<=i<b@.len() implies digest_byte(#[trigger] b@[i]) by { assert(i==0 || i==1 || i==2); }
        }
        let x=portable_digest_bytes(&a);
        let y=portable_digest_bytes(&b);
        proof {
            assert(x@[1]==b'-' && y@[1]==b'h');
            assert(x@==y@);
        }
    }

    #[cfg(cockpit_verus_negative_supervisor_sequence_drop)]
    fn portable_sequence_cannot_drop_input_bytes() {
        let a=[b'a',b':'];
        proof {
            assert forall|i:int| 0<=i<a@.len() implies digest_byte(#[trigger] a@[i]) by { assert(i==0 || i==1); }
        }
        let x=portable_digest_bytes(&a);
        assert(x.len()==1);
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
