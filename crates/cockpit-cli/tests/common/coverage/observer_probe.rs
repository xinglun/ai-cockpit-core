use std::{env, process::ExitCode};

fn main() -> ExitCode {
    if let Some(lock_path) = env::var_os("OBSERVER_PROBE_REQUIRE_UNLOCKED") {
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock_path)
            .unwrap();
        return if lock.try_lock().is_ok() {
            ExitCode::SUCCESS
        } else {
            ExitCode::from(23)
        };
    }
    if let Some(release) = env::var_os("OBSERVER_PROBE_RELEASE") {
        if env::args().nth(1).as_deref() == Some("hold") {
            std::fs::write(env::var_os("OBSERVER_PROBE_ALIVE").unwrap(), []).unwrap();
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
            while !std::path::Path::new(&release).is_file() && std::time::Instant::now() < deadline
            {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            return ExitCode::SUCCESS;
        }
        std::process::Command::new(env::current_exe().unwrap())
            .arg("hold")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        return ExitCode::from(17);
    }
    println!("threads={}", env::var("RUST_TEST_THREADS").unwrap());
    for argument in env::args().skip(1) {
        println!("{argument}");
    }
    ExitCode::from(
        env::var("OBSERVER_PROBE_EXIT")
            .unwrap()
            .parse::<u8>()
            .unwrap(),
    )
}
