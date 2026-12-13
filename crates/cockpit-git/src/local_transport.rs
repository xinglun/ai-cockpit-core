use std::{borrow::Cow, path::Path, process::Command};

pub(crate) struct LocalGitTransport<'a> {
    operand: Cow<'a, str>,
}

impl<'a> LocalGitTransport<'a> {
    pub(crate) fn from_exact_target(bound: &'a str) -> Option<Self> {
        let path = Path::new(bound);
        if !path.is_absolute() {
            return None;
        }
        #[cfg(windows)]
        let operand = native_operand(bound)?;
        #[cfg(not(windows))]
        let operand = Cow::Borrowed(bound);
        let actual = Path::new(operand.as_ref()).canonicalize().ok()?;
        #[cfg(windows)]
        let matches_bound = actual.as_os_str() == path.as_os_str();
        #[cfg(not(windows))]
        let matches_bound = actual == path;
        if !matches_bound {
            return None;
        }
        Some(Self { operand })
    }

    pub(crate) fn operand(&self) -> &str {
        self.operand.as_ref()
    }
}

pub(crate) enum ObservationTransport<'a> {
    Local(Cow<'a, str>),
    Unchanged(&'a str),
}

impl<'a> ObservationTransport<'a> {
    pub(crate) fn from_bound_target(bound: &'a str, configured_ssh: bool) -> Option<Self> {
        if configured_ssh {
            return Some(Self::Unchanged(bound));
        }
        #[cfg(not(windows))]
        let local = Path::new(bound)
            .is_absolute()
            .then_some(Cow::Borrowed(bound));
        #[cfg(windows)]
        let local = {
            let converted = LocalGitTransport::from_exact_target(bound);
            if converted.is_none() && is_windows_namespace_path(bound) {
                return None;
            }
            converted.map(|value| value.operand)
        };
        Some(local.map_or(Self::Unchanged(bound), Self::Local))
    }

    pub(crate) fn operand(&self) -> &str {
        match self {
            Self::Local(local) => local.as_ref(),
            Self::Unchanged(original) => original,
        }
    }

    pub(crate) fn constrain_local(&self, command: &mut Command) {
        if matches!(self, Self::Local(_)) {
            command.env("GIT_ALLOW_PROTOCOL", "file");
        }
    }
}

#[cfg(windows)]
fn native_operand(bound: &str) -> Option<Cow<'_, str>> {
    use std::path::{Component, Prefix};
    let mut components = Path::new(bound).components();
    let Component::Prefix(prefix) = components.next()? else {
        return None;
    };
    let Prefix::VerbatimDisk(drive) = prefix.kind() else {
        return None;
    };
    if components.next()? != Component::RootDir {
        return None;
    }
    let mut operand = format!("{}:/", char::from(drive));
    for component in components {
        let Component::Normal(name) = component else {
            return None;
        };
        let name = name.to_str()?;
        if name.contains(['/', '\\', ':']) || name == "." || name == ".." {
            return None;
        }
        if !operand.ends_with('/') {
            operand.push('/');
        }
        operand.push_str(name);
    }
    Some(Cow::Owned(operand))
}

#[cfg(windows)]
fn is_windows_namespace_path(bound: &str) -> bool {
    use std::path::{Component, Prefix};
    matches!(
        Path::new(bound).components().next(),
        Some(Component::Prefix(prefix)) if matches!(
            prefix.kind(),
            Prefix::Verbatim(_) | Prefix::VerbatimUNC(..) |
            Prefix::VerbatimDisk(_) | Prefix::DeviceNS(_) | Prefix::UNC(..)
        )
    )
}

#[cfg(test)]
mod tests;
