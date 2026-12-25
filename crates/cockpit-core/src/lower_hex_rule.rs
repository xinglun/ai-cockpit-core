macro_rules! lower_hex_byte {
    ($byte:ident) => {
        matches!($byte, b'0'..=b'9' | b'a'..=b'f')
    };
}

macro_rules! lower_hex_scan {
    ($wrapper:ident, $bytes:ident, $start:ident, $index:ident, [$($invariant:tt)*]) => {
        $wrapper! {{
            let mut $index = $start;
            while $index < $bytes.len() $($invariant)* {
                if !ascii_hex($bytes[$index]) {
                    return false;
                }
                $index += 1;
            }
            true
        }}
    };
}

macro_rules! lower_hex_width_scan {
    ($wrapper:ident, $bytes:ident, $widths:ident, $index:ident, [$($invariant:tt)*]) => {
        $wrapper! {{
            let mut $index = 0;
            while $index < $widths.len() $($invariant)* {
                if $widths[$index] == $bytes.len() {
                    return all_lower_hex_from($bytes, 0);
                }
                $index += 1;
            }
            false
        }}
    };
}

pub(crate) use {lower_hex_byte, lower_hex_scan, lower_hex_width_scan};
