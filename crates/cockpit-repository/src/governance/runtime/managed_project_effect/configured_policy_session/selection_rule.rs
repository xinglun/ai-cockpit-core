macro_rules! select_synced_object_policy {
    ($snapshot:expr, $held:ident, $endpoint_matches:expr, $local:expr, $observed:ident, $local_matches:expr) => {{
        match $snapshot {
            Some($held) if $endpoint_matches => {
                let consistency = match $local {
                    Some($observed) if $local_matches => LocalObjectRuleConsistency::MatchesSynced,
                    Some(_) => LocalObjectRuleConsistency::DivergedFromSync,
                    None => LocalObjectRuleConsistency::Unavailable,
                };
                Some(($held, consistency))
            }
            _ => None,
        }
    }};
}

pub(crate) use select_synced_object_policy;
