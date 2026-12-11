macro_rules! portable_supervisor_digest_byte {
    ($byte:expr) => {{
        let byte = $byte;
        if byte == b':' { b'-' } else { byte }
    }};
}

pub(super) use portable_supervisor_digest_byte;
