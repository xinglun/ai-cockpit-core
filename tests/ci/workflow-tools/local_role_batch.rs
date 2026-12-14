use std::{
    num::NonZeroUsize,
    sync::{
        OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
};

pub(super) fn capacity(
    cpu_count: NonZeroUsize,
    role_count: NonZeroUsize,
    requested: Option<&str>,
) -> Result<(NonZeroUsize, NonZeroUsize), &'static str> {
    let max = cpu_count.min(role_count);
    let slots = match requested {
        Some(raw) => raw
            .parse::<NonZeroUsize>()
            .ok()
            .filter(|slots| *slots <= max)
            .ok_or(
                "COCKPIT_LOCAL_ROLE_SLOTS must be between one and the lesser of CPU and role count",
            )?,
        None => max.min(NonZeroUsize::new(2).expect("two is positive")),
    };
    let threads =
        NonZeroUsize::new(cpu_count.get() / slots.get()).expect("slots do not exceed CPUs");
    Ok((slots, threads))
}

pub(super) fn partition<T>(roles: &[T], shards: NonZeroUsize) -> Vec<Vec<&T>> {
    let count = shards.get().min(roles.len());
    let mut groups = (0..count).map(|_| Vec::new()).collect::<Vec<_>>();
    for (index, role) in roles.iter().enumerate() {
        groups[index % count].push(role);
    }
    groups
}

pub(super) fn run_roles<T: Sync, R: Send + Sync>(
    roles: &[T],
    slots: NonZeroUsize,
    run: impl Fn(&T) -> R + Sync,
) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let results: Vec<OnceLock<R>> = roles.iter().map(|_| OnceLock::new()).collect();
    thread::scope(|scope| {
        for _ in 0..slots.get().min(roles.len()) {
            scope.spawn(|| {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(role) = roles.get(index) else { break };
                    assert!(results[index].set(run(role)).is_ok());
                }
            });
        }
    });
    results
        .into_iter()
        .map(|result| result.into_inner().expect("role result missing"))
        .collect()
}

#[cfg(test)]
#[path = "local_role_batch_tests.rs"]
mod tests;
