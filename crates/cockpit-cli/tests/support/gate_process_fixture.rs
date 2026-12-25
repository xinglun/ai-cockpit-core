use std::{
    env, fs,
    io::{self, Write},
    path::Path,
    process::{self, Command},
    thread,
    time::Duration,
};

fn main() {
    let mut args = env::args().skip(1);
    let operation = args.next().unwrap();
    match operation.as_str() {
        "stdout" => println!("{}", args.next().unwrap()),
        "stderr" => eprintln!("{}", args.next().unwrap()),
        "failure" => {
            let code = args.next().unwrap().parse().unwrap();
            println!("{}", args.next().unwrap());
            if let Some(size) = args.next() {
                println!("{}", "x".repeat(size.parse().unwrap()));
            }
            process::exit(code);
        }
        "bytes" => io::stdout()
            .write_all(args.next().unwrap().as_bytes())
            .unwrap(),
        "oversize" => io::stdout()
            .write_all(&vec![b'x'; args.next().unwrap().parse().unwrap()])
            .unwrap(),
        "count" => {
            let path = args.next().unwrap();
            let count = if Path::new(&path).exists() {
                fs::read_to_string(&path).unwrap().parse::<u32>().unwrap()
            } else {
                0
            };
            fs::write(path, (count + 1).to_string()).unwrap();
        }
        "delayed-marker" => {
            let marker = args.next().unwrap();
            let delay_seconds: u64 = args.next().unwrap().parse().unwrap();
            #[cfg(target_os = "linux")]
            let trace_path = args.next();
            #[cfg(target_os = "linux")]
            let started = std::time::Instant::now();
            #[cfg(target_os = "linux")]
            trace(
                trace_path.as_deref().map(Path::new),
                started,
                "child.wait.in",
            );
            thread::sleep(Duration::from_secs(delay_seconds));
            #[cfg(target_os = "linux")]
            trace(
                trace_path.as_deref().map(Path::new),
                started,
                "child.wait.out",
            );
            #[cfg(target_os = "linux")]
            trace(
                trace_path.as_deref().map(Path::new),
                started,
                "child.marker.in",
            );
            fs::File::create_new(marker).unwrap();
            #[cfg(target_os = "linux")]
            trace(
                trace_path.as_deref().map(Path::new),
                started,
                "child.marker.out",
            );
        }
        "mark-and-wait" => {
            fs::File::create_new(args.next().unwrap()).unwrap();
            thread::sleep(Duration::from_secs(10));
        }
        "timeout-parent" => {
            let marker = args.next().unwrap();
            let marker_delay = args.next().unwrap();
            #[cfg(target_os = "linux")]
            let published = args.next();
            #[cfg(target_os = "linux")]
            let started = std::time::Instant::now();
            #[cfg(target_os = "linux")]
            let trace_path = published
                .as_deref()
                .map(|path| Path::new(path).with_extension("trace"));
            #[cfg(target_os = "linux")]
            trace(trace_path.as_deref(), started, "parent.enter");
            let mut command = Command::new(env::current_exe().unwrap());
            command.arg("delayed-marker").arg(marker).arg(marker_delay);
            #[cfg(target_os = "linux")]
            if let Some(path) = &trace_path {
                command.arg(path);
            }
            #[cfg(target_os = "linux")]
            trace(trace_path.as_deref(), started, "spawn.in");
            let child = command.spawn().unwrap();
            let _ = child.id();
            #[cfg(target_os = "linux")]
            trace(trace_path.as_deref(), started, "spawn.out");
            #[cfg(target_os = "linux")]
            if let Some(published) = published {
                publish_process(&published, child.id(), started);
            }
            #[cfg(target_os = "linux")]
            trace(trace_path.as_deref(), started, "parent.wait.in");
            thread::sleep(Duration::from_secs(10));
            #[cfg(target_os = "linux")]
            trace(trace_path.as_deref(), started, "parent.wait.out");
        }
        _ => panic!("unknown synthetic process fixture operation: {operation}"),
    }
}

#[cfg(target_os = "linux")]
fn trace(path: Option<&Path>, started: std::time::Instant, step: &str) {
    if let Some(path) = path {
        let record = format!(
            "pid={} elapsed_us={} step={step}\n",
            process::id(),
            started.elapsed().as_micros()
        );
        if let Err(error) = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .and_then(|mut file| file.write_all(record.as_bytes()))
        {
            eprintln!("fixture trace {step}: {error}");
        }
    }
}

#[cfg(target_os = "linux")]
fn publish_process(published: &str, pid: u32, started: std::time::Instant) {
    fn stat(path: &str) -> Vec<String> {
        fs::read_to_string(path)
            .unwrap()
            .rsplit_once(") ")
            .unwrap()
            .1
            .split_whitespace()
            .map(str::to_owned)
            .collect()
    }
    let trace_path = Path::new(published).with_extension("trace");
    trace(Some(&trace_path), started, "child.stat.in");
    let child = stat(&format!("/proc/{pid}/stat"));
    trace(Some(&trace_path), started, "child.stat.out");
    trace(Some(&trace_path), started, "parent.stat.in");
    let parent = stat("/proc/self/stat");
    trace(Some(&trace_path), started, "parent.stat.out");
    let parent_id = process::id();
    assert_eq!(child[1].parse::<u32>().unwrap(), parent_id);
    let pending = Path::new(published).with_extension("pending");
    trace(Some(&trace_path), started, "pending.create.in");
    let mut file = fs::File::create_new(&pending).unwrap();
    trace(Some(&trace_path), started, "pending.create.out");
    trace(Some(&trace_path), started, "pending.write.in");
    write!(
        file,
        r#"{{"pid":{pid},"parent":{parent_id},"group":{},"session":{},"parentSession":{},"start":"{}"}}"#,
        child[2], child[3], parent[3], child[19]
    )
    .unwrap();
    trace(Some(&trace_path), started, "pending.write.out");
    trace(Some(&trace_path), started, "pending.sync.in");
    file.sync_all().unwrap();
    trace(Some(&trace_path), started, "pending.sync.out");
    trace(Some(&trace_path), started, "identity.rename.in");
    fs::rename(pending, published).unwrap();
    trace(Some(&trace_path), started, "identity.rename.out");
}
