macro_rules! predecessor_decimal_digit {
    ($byte:expr) => {{
        let byte = $byte;
        matches!(byte, b'0'..=b'9')
    }};
}

macro_rules! predecessor_decimal_component {
    ($wrapper:ident, $bytes:ident, $start:ident, $i:ident, $value:ident, $next_value:ident,
        [$($bad_start:tt)*], [$($zero:tt)*], [$($invariant:tt)*], [$($overflow:tt)*], [$($advance:tt)*], [$($finish:tt)*]) => {
        $wrapper! {{
            if $start >= $bytes.len() || !predecessor_decimal_digit!($bytes[$start]) {
                $($bad_start)*
                return None;
            }
            if $bytes[$start] == b'0' && $start + 1 < $bytes.len() && predecessor_decimal_digit!($bytes[$start + 1]) {
                $($zero)*
                return None;
            }
            let mut $i = $start;
            let mut $value = 0u64;
            while $i < $bytes.len() && predecessor_decimal_digit!($bytes[$i]) $($invariant)* {
                let digit = ($bytes[$i] - b'0') as u128;
                let $next_value = $value as u128 * 10u128 + digit;
                if $next_value > u64::MAX as u128 {
                    $($overflow)*
                    return None;
                }
                $($advance)*
                $value = $next_value as u64;
                $i += 1;
            }
            $($finish)*
            Some(($value, $i))
        }}
    };
}

macro_rules! predecessor_tag_version {
    ($wrapper:ident, $bytes:ident, $a:ident, $i:ident, $b:ident, $j:ident, $c:ident, $k:ident, $parsed:ident,
      [$($bad_prefix:tt)*], [$($bad_first:tt)*], [$($bad_sep1:tt)*], [$($bad_second:tt)*],
      [$($bad_sep2:tt)*], [$($bad_third:tt)*], [$($bad_end:tt)*], [$($finish:tt)*]) => {
        $wrapper! {{
            if $bytes.is_empty() || $bytes[0] != b'v' {
                $($bad_prefix)*
                return None;
            }
            let ($a,$i) = match component($bytes, 1) {
                Some(value) => value,
                None => { $($bad_first)* return None; }
            };
            if $i == $bytes.len() || $bytes[$i] != b'.' {
                $($bad_sep1)*
                return None;
            }
            let ($b,$j) = match component($bytes, $i + 1) {
                Some(value) => value,
                None => { $($bad_second)* return None; }
            };
            if $j == $bytes.len() || $bytes[$j] != b'.' {
                $($bad_sep2)*
                return None;
            }
            let ($c,$k) = match component($bytes, $j + 1) {
                Some(value) => value,
                None => { $($bad_third)* return None; }
            };
            if $k != $bytes.len() {
                $($bad_end)*
                return None;
            }
            let $parsed = ($a,$b,$c);
            $($finish)*
            Some($parsed)
        }}
    };
}

macro_rules! predecessor_version_array {
    ($version:expr) => {
        match $version {
            Some((a, b, c)) => Some([a, b, c]),
            None => None,
        }
    };
}

pub(crate) use {
    predecessor_decimal_component, predecessor_decimal_digit, predecessor_tag_version,
    predecessor_version_array,
};
