macro_rules! candidate_manifest_version {
    ($observed:expr, $wanted:expr, $empty:expr, $equal:expr) => {{
        match $observed {
            Some(version) if !($equal)(version, $empty) => {
                Some((version, ($equal)(version, $wanted)))
            }
            _ => None,
        }
    }};
}

pub(super) use candidate_manifest_version;

macro_rules! candidate_lock_package_stale {
    ($name:expr, $version:expr, $wanted:expr, $equal:expr, $len:expr, $at:expr) => {{
        let name = $name;
        ($len)(name, 8)
            && ($at)(name, 0) == b'c'
            && ($at)(name, 1) == b'o'
            && ($at)(name, 2) == b'c'
            && ($at)(name, 3) == b'k'
            && ($at)(name, 4) == b'p'
            && ($at)(name, 5) == b'i'
            && ($at)(name, 6) == b't'
            && ($at)(name, 7) == b'-'
            && !($equal)($version, $wanted)
    }};
}

pub(super) use candidate_lock_package_stale;

macro_rules! candidate_lock_scan {
    ($wrapper:ident, $packages:ident, $wanted:ident, $index:ident, $stale:ident,
        $read:ident, $select:ident, $insert:ident, [$($invariant:tt)*]) => {
        $wrapper! {{
            let mut $index = 0;
            while $index < $packages.len() $($invariant)* {
                let (name, version) = match $read($packages, $index) {
                    Ok(pair) => pair,
                    Err(error) => return Err(error),
                };
                if $select(name, version, $wanted) {
                    $insert(&mut $stale, name);
                }
                $index += 1;
            }
            Ok($stale)
        }}
    };
}

pub(super) use candidate_lock_scan;

macro_rules! candidate_lock_nonempty_field {
    ($field:expr, $empty:expr, $error:expr) => {
        match $field {
            Some(value) if !($empty)(value) => Ok(value),
            _ => Err($error),
        }
    };
}

pub(super) use candidate_lock_nonempty_field;

macro_rules! candidate_lock_fields {
    ($name:expr, $version:expr) => {{
        let name = match $name {
            Ok(name) => name,
            Err(error) => return Err(error),
        };
        let version = match $version {
            Ok(version) => version,
            Err(error) => return Err(error),
        };
        Ok((name, version))
    }};
}

pub(super) use candidate_lock_fields;
