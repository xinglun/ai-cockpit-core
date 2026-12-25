pub(super) fn capture() -> String {
    use std::fmt::Write as _;
    use std::io::Read as _;
    use std::path::{Component, Path};
    let read = |path: &Path| {
        let mut result = String::new();
        std::fs::File::open(path)
            .ok()?
            .take(2048)
            .read_to_string(&mut result)
            .ok()?;
        (result.len() < 2048).then_some(result)
    };
    let soft_process_limit = read(Path::new("/proc/self/limits")).and_then(|text| {
        let value = text
            .lines()
            .find_map(|line| line.strip_prefix("Max processes"))?
            .split_whitespace()
            .next()?;
        (value == "unlimited" || value.parse::<u64>().is_ok()).then(|| value.to_owned())
    });
    let process_threads = read(Path::new("/proc/self/status")).and_then(|text| {
        text.lines()
            .find_map(|line| line.strip_prefix("Threads:"))?
            .trim()
            .parse::<u64>()
            .ok()
    });
    let mut snapshot = format!(
        "process_soft_task_limit={soft_process_limit:?} process_threads={process_threads:?}"
    );
    let Some(group) = read(Path::new("/proc/self/cgroup")) else {
        return format!("{snapshot} cgroup-v2-unavailable");
    };
    let Some(path) = group.lines().find_map(|line| line.strip_prefix("0::/")) else {
        return format!("{snapshot} cgroup-v2-unavailable");
    };
    if !Path::new(path)
        .components()
        .all(|part| matches!(part, Component::Normal(_)))
    {
        return format!("{snapshot} cgroup-v2-unavailable");
    }
    let root = Path::new("/sys/fs/cgroup");
    let own = root.join(path);
    for (depth, group) in own
        .ancestors()
        .take_while(|p| p.starts_with(root))
        .take(12)
        .enumerate()
    {
        let value = |name: &str| {
            read(&group.join(name)).and_then(|text| {
                let token = text.trim();
                (token == "max" || token.parse::<u64>().is_ok()).then(|| token.to_owned())
            })
        };
        let counter = |name: &str, key: &str| {
            read(&group.join(name)).and_then(|text| {
                text.lines().find_map(|line| {
                    let (name, count) = line.split_once(' ')?;
                    (name == key).then(|| count.parse::<u64>().ok()).flatten()
                })
            })
        };
        let _ = write!(
            snapshot,
            " scope_depth={depth} tasks={:?} task_limit={:?} task_limit_events={:?} memory_max_events={:?} oom_events={:?}",
            value("pids.current"),
            value("pids.max"),
            counter("pids.events", "max"),
            counter("memory.events", "max"),
            counter("memory.events", "oom"),
        );
    }
    snapshot
}
