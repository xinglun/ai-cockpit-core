macro_rules! assignment_name_byte {
    ($byte:expr, $i:expr) => {{
        let byte = $byte;
        match byte {
            b'_' | b'A'..=b'Z' | b'a'..=b'z' => true,
            b'0'..=b'9' => $i > 0,
            _ => false,
        }
    }};
}
macro_rules! assignment_scan {
    ($wrapper:ident, $bytes:ident, $i:ident, [$($inv:tt)*], [$($equal:tt)*], [$($invalid:tt)*], [$($finish:tt)*]) => {
        $wrapper! {{
            let mut $i = 0usize;
            while $i < $bytes.len() $($inv)* {
                if $bytes[$i] == b'=' {
                    $($equal)*
                    return $i + 1 < $bytes.len();
                }
                if !assignment_name_byte!($bytes[$i], $i) {
                    $($invalid)*
                    return false;
                }
                $i += 1;
            }
            $($finish)*
            false
        }}
    };
}
macro_rules! environment_prefix_count {
    ($wrapper:ident, $args:ident, $i:ident, [$($inv:tt)*], [$($stop:tt)*], [$($advance:tt)*], [$($finish:tt)*]) => {
        $wrapper! {{
            let mut $i = 0usize;
            while $i < $args.len() $($inv)* {
                if !is_environment_assignment(&$args[$i]) {
                    $($stop)*
                    return $i;
                }
                $($advance)*
                $i += 1;
            }
            $($finish)*
            $i
        }}
    };
}
macro_rules! environment_target_index {
    ($is_env:expr, $count:expr, $len:expr) => {{
        if $is_env && $count > 0 && $count < $len {
            Some($count)
        } else {
            None
        }
    }};
}
macro_rules! literal_environment_program {
    ($program:expr) => {{
        let program = $program;
        program.len() == 3 && program[0] == b'e' && program[1] == b'n' && program[2] == b'v'
    }};
}
pub(crate) use {
    assignment_name_byte, assignment_scan, environment_prefix_count, environment_target_index,
    literal_environment_program,
};
