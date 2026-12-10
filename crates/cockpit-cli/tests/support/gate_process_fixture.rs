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
            thread::sleep(Duration::from_secs(2));
            fs::File::create_new(args.next().unwrap()).unwrap();
        }
        "mark-and-wait" => {
            fs::File::create_new(args.next().unwrap()).unwrap();
            thread::sleep(Duration::from_secs(10));
        }
        "timeout-parent" => {
            let marker = args.next().unwrap();
            let child = Command::new(env::current_exe().unwrap())
                .arg("delayed-marker")
                .arg(marker)
                .spawn()
                .unwrap();
            let _ = child.id();
            #[cfg(target_os = "linux")]
            if let Some(published) = args.next() {
                publish_process(&published, child.id());
            }
            thread::sleep(Duration::from_secs(10));
        }
        _ => panic!("unknown synthetic process fixture operation: {operation}"),
    }
}

#[cfg(target_os = "linux")]
fn publish_process(published: &str, pid: u32) {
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
    let child = stat(&format!("/proc/{pid}/stat"));
    let parent = stat("/proc/self/stat");
    let parent_id = process::id();
    assert_eq!(child[1].parse::<u32>().unwrap(), parent_id);
    let pending = Path::new(published).with_extension("pending");
    let mut file = fs::File::create_new(&pending).unwrap();
    write!(
        file,
        r#"{{"pid":{pid},"parent":{parent_id},"group":{},"session":{},"parentSession":{},"start":"{}"}}"#,
        child[2], child[3], parent[3], child[19]
    )
    .unwrap();
    file.sync_all().unwrap();
    fs::rename(pending, published).unwrap();
}
