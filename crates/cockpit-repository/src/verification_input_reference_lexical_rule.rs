macro_rules! observation_relative_reference_bad_at {
    ($bytes:ident, $i:ident) => {{
        let byte = $bytes[$i];
        if byte == b'\\' || byte == b':' || byte == 0 {
            true
        } else if byte == b'/' {
            $i == 0 || $i + 1 == $bytes.len() || $bytes[$i - 1] == b'/'
        } else if byte == b'.' && ($i == 0 || $bytes[$i - 1] == b'/') {
            let remaining = $bytes.len() - $i;
            remaining == 1
                || $bytes[$i + 1] == b'/'
                || ($bytes[$i + 1] == b'.' && (remaining == 2 || $bytes[$i + 2] == b'/'))
        } else {
            false
        }
    }};
}
macro_rules! observation_relative_reference_lexical {
    ($wrapper:ident, $bytes:ident, $i:ident, [$($inv:tt)*], [$($reject:tt)*], [$($finish:tt)*]) => {
        $wrapper! {{
            if $bytes.is_empty() || $bytes[0] == b'-' {
                return false;
            }
            let mut $i = 0usize;
            while $i < $bytes.len() $($inv)* {
                if observation_relative_reference_bad_at_fn($bytes, $i) {
                    $($reject)*
                    return false;
                }
                $i += 1;
            }
            $($finish)*
            true
        }}
    };
}
pub(crate) use {observation_relative_reference_bad_at, observation_relative_reference_lexical};
