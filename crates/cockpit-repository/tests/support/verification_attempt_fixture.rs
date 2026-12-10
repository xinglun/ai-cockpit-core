use std::{
    env,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::Path,
    process,
};

fn stdout(text: &str) -> io::Result<()> {
    let mut stdout = io::stdout().lock();
    stdout.write_all(text.as_bytes())?;
    stdout.flush()
}

fn append_counter(path: &str) -> io::Result<()> {
    OpenOptions::new()
        .append(true)
        .create(true)
        .open(path)?
        .write_all(b"x")
}

fn main() -> io::Result<()> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    let args = args.iter().map(String::as_str).collect::<Vec<_>>();
    if !Path::new(".ai/verification-attempt-fixture").is_file() {
        return Err(io::Error::other(
            "expected the isolated verification fixture checkout",
        ));
    }
    match args.as_slice() {
        ["emit", text] => stdout(text),
        ["emit-and-exit", text, code] => {
            stdout(text)?;
            process::exit(code.parse().expect("fixture exit code"));
        }
        ["post-snapshot-failure"] => {
            fs::rename(".git", ".git-after-execution")?;
            stdout("retained-node-output")
        }
        ["write-witness"] => fs::write(".ai/child-witness", b"must-not-run"),
        ["replace-evidence"] => {
            fs::rename(".ai/evidence", ".ai/evidence-retained")?;
            fs::create_dir(".ai/evidence")?;
            fs::write(".ai/child-witness", b"child-finished")
        }
        ["count-output", counter] => {
            append_counter(counter)?;
            stdout("local-node-real-output")
        }
        ["checkpoint-fault", mode, code] => {
            if Path::new(mode).is_file() {
                fs::rename(".git", ".git-retained")?;
                stdout("checkpoint-only-output")?;
                let mut stderr = io::stderr().lock();
                stderr.write_all(b"checkpoint-only-error")?;
                stderr.flush()?;
                process::exit(code.parse().expect("fixture exit code"));
            }
            stdout("exact-old-success")
        }
        ["mixed-first", mode] => {
            if Path::new(mode).is_file() {
                process::exit(7);
            }
            stdout("mixed-first")
        }
        ["count-fail-once", counter, mode] => {
            append_counter(counter)?;
            if Path::new(mode).is_file() {
                fs::remove_file(mode)?;
                stdout("real-failure")?;
                process::exit(7);
            }
            stdout("cache-fallback-success")
        }
        _ => Err(io::Error::other("unknown verification fixture operation")),
    }
}
