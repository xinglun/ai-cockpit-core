macro_rules! exact_configured_ssh_binding {
    ($wanted:expr, $raw_fetch:expr, $raw_push:expr, $resolved_fetch:expr, $resolved_push:expr, $equal:expr) => {{
        let wanted = $wanted;
        (match $raw_fetch {
            Ok(Some(value)) => ($equal)(value, wanted),
            _ => false,
        }) && (match $raw_push {
            Ok(Some(value)) => ($equal)(value, wanted),
            Ok(None) => true,
            Err(_) => false,
        }) && (match $resolved_fetch {
            Some(value) => ($equal)(value, wanted),
            None => false,
        }) && (match $resolved_push {
            Some(value) => ($equal)(value, wanted),
            None => false,
        })
    }};
}

pub(crate) use exact_configured_ssh_binding;
