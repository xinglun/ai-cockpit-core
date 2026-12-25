macro_rules! portable_supervisor_digest_byte {
    ($byte:expr) => {{
        let byte = $byte;
        if byte == b':' { b'-' } else { byte }
    }};
}

pub(super) use portable_supervisor_digest_byte;

macro_rules! portable_supervisor_digest_loop {
    ($wrapper:ident, $bytes:ident, $output:ident, $index:ident, $convert:path, [$($inv:tt)*]) => {
        $wrapper! {{
            let mut $index = 0;
            while $index < $bytes.len() $($inv)* {
                $output.push($convert(portable_supervisor_digest_byte!($bytes[$index])));
                $index += 1;
            }
            $output
        }}
    };
}

macro_rules! portable_supervisor_native_expr {
    ($($body:tt)*) => { $($body)* };
}

pub(super) use {portable_supervisor_digest_loop, portable_supervisor_native_expr};
