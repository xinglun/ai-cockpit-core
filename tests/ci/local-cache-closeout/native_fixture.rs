use std::{env, fs::OpenOptions, io::Write, path::PathBuf, process};

unsafe extern "C" {
    fn raise(signal: i32) -> i32;
}

fn main() {
    let mut args = env::args_os().skip(1);
    let Some(target) = args.next().map(PathBuf::from) else {
        process::exit(67)
    };
    if env::var_os("CARGO_TARGET_DIR").map(PathBuf::from).as_ref() != Some(&target) {
        process::exit(68);
    }
    let Some(mode) = args.next() else {
        process::exit(69)
    };
    match mode.to_str() {
        Some("terminated") => {
            unsafe { raise(9) };
            process::exit(70);
        }
        Some("ordinary-failure") => process::exit(37),
        Some(value) => {
            let mut output = OpenOptions::new()
                .create(true)
                .append(true)
                .open(target.join("product"))
                .unwrap();
            output.write_all(value.as_bytes()).unwrap();
        }
        None => process::exit(71),
    }
}
