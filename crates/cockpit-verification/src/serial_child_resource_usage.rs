use serde_json::{Value, json};

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Counters {
    user_cpu_us: u64,
    system_cpu_us: u64,
    read_blocks: u64,
    written_blocks: u64,
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
impl Counters {
    fn capture() -> Option<Self> {
        let mut usage = std::mem::MaybeUninit::<libc::rusage>::uninit();
        if unsafe { libc::getrusage(libc::RUSAGE_CHILDREN, usage.as_mut_ptr()) } != 0 {
            return None;
        }
        let usage = unsafe { usage.assume_init() };
        let micros = |time: libc::timeval| {
            let seconds = u64::try_from(time.tv_sec).ok()?;
            let fraction = u64::try_from(time.tv_usec).ok()?;
            if fraction >= 1_000_000 {
                return None;
            }
            seconds.checked_mul(1_000_000)?.checked_add(fraction)
        };
        Some(Self {
            user_cpu_us: micros(usage.ru_utime)?,
            system_cpu_us: micros(usage.ru_stime)?,
            read_blocks: u64::try_from(usage.ru_inblock).ok()?,
            written_blocks: u64::try_from(usage.ru_oublock).ok()?,
        })
    }

    fn delta(self, before: Self) -> Option<Self> {
        Some(Self {
            user_cpu_us: self.user_cpu_us.checked_sub(before.user_cpu_us)?,
            system_cpu_us: self.system_cpu_us.checked_sub(before.system_cpu_us)?,
            read_blocks: self.read_blocks.checked_sub(before.read_blocks)?,
            written_blocks: self.written_blocks.checked_sub(before.written_blocks)?,
        })
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub fn measure_serial_child_resources<T>(operation: impl FnOnce() -> T) -> (T, Value) {
    let before = Counters::capture();
    let outcome = operation();
    let delta = before.and_then(|start| Counters::capture()?.delta(start));
    let measured = delta.map_or_else(
        || json!({"available":false,"reason":"child_resource_counters_unavailable"}),
        |value| {
            json!({
                "available": true,
                "scope": "serial_reaped_children",
                "cpuUserMicros": value.user_cpu_us,
                "cpuSystemMicros": value.system_cpu_us,
                "inputBlockOperations": value.read_blocks,
                "outputBlockOperations": value.written_blocks,
                "aggregatePeakMemory": {"available":false,"reason":"not_a_cumulative_counter"},
                "logicalIoBytes": {"available":false,"reason":"block_operations_are_not_bytes"}
            })
        },
    );
    (outcome, measured)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn measure_serial_child_resources<T>(operation: impl FnOnce() -> T) -> (T, Value) {
    (
        operation(),
        json!({"available":false,"reason":"child_resource_counters_not_supported"}),
    )
}

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod tests {
    use super::Counters;

    #[test]
    fn deltas_cover_only_additive_child_counters() {
        let before = Counters {
            user_cpu_us: 18_000,
            system_cpu_us: 3_000,
            read_blocks: 2,
            written_blocks: 7,
        };
        let after = Counters {
            user_cpu_us: 21_000,
            system_cpu_us: 3_500,
            read_blocks: 2,
            written_blocks: 9,
        };
        assert_eq!(
            after.delta(before),
            Some(Counters {
                user_cpu_us: 3_000,
                system_cpu_us: 500,
                read_blocks: 0,
                written_blocks: 2,
            })
        );
        assert_eq!(before.delta(after), None);
    }
}
