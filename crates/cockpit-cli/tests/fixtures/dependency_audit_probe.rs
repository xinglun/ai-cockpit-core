use std::{env, fs::OpenOptions, io::Write, path::Path, process};

fn main() {
    let args = env::args_os().skip(1).collect::<Vec<_>>();
    if args.len() == 1 && args[0] == "--version" {
        println!("cargo-audit 0.22.2");
        return;
    }
    if args.len() != 8
        || args[0] != "audit"
        || args[1] != "--no-fetch"
        || args[2] != "--json"
        || args[3] != "--db"
        || args[5] != "--file"
        || args[7] != "--no-yanked"
    {
        process::exit(42);
    }
    let cargo_home = env::var_os("CARGO_HOME").expect("temporary Cargo home");
    if !Path::new(&args[6]).is_file()
        || Path::new(".cargo/audit.toml").exists()
        || Path::new(&cargo_home).join("audit.toml").exists()
    {
        process::exit(43);
    }
    if let Some(path) = env::var_os("COCKPIT_TEST_AUDIT_ATTEMPTS") {
        let mut attempts = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap();
        let first = attempts.metadata().unwrap().len() == 0;
        attempts.write_all(b"scan\n").unwrap();
        if first && env::var_os("COCKPIT_TEST_AUDIT_EMPTY_FIRST").is_some() {
            return;
        }
    }
    if env::var_os("COCKPIT_TEST_AUDIT_DATABASE_DRIFT").is_some() {
        std::fs::write(Path::new(&args[4]).join("fixture-drift"), "changed").unwrap();
    }
    if let Some(lock) = env::var_os("COCKPIT_TEST_AUDIT_LOCKFILE_DRIFT") {
        std::fs::write(
            lock,
            "version = 4\n[[package]]\nname = \"fixture\"\nversion = \"0.2.0\"\n",
        )
        .unwrap();
    }
    println!(
        "{}",
        env::var("COCKPIT_TEST_AUDIT_REPORT").expect("fixture report")
    );
    process::exit(
        env::var("COCKPIT_TEST_AUDIT_EXIT")
            .expect("fixture exit code")
            .parse()
            .expect("numeric fixture exit code"),
    );
}
