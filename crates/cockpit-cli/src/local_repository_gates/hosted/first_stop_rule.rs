macro_rules! diagnostic_first_stop {
    ($now:expr, $signal:expr, $owner:expr, $local:expr, $completed:expr) => {{
        let now = $now;
        let signal = $signal;
        let completed = $completed;
        let owner = $owner;
        let local = $local;
        if signal {
            Some(CaptureStop::Interrupted)
        } else {
            let owner = match owner {
                Some(at) if at <= now => Some(at),
                _ => None,
            };
            let local = match local {
                Some(at) if at <= now => Some(at),
                _ => None,
            };
            if completed && (owner.is_some() || local.is_some()) {
                Some(CaptureStop::Drain)
            } else {
                match (owner, local) {
                    (Some(a), Some(b)) if a == b => Some(CaptureStop::Both),
                    (Some(a), Some(b)) if b < a => Some(CaptureStop::Local),
                    (Some(_), _) => Some(CaptureStop::Owner),
                    (None, Some(_)) => Some(CaptureStop::Local),
                    (None, None) => None,
                }
            }
        }
    }};
}

pub(super) use diagnostic_first_stop;
