use crate::{GitRepository, with_read_only_observation};
use std::{net::Ipv4Addr, process::Command};

mod binding_rule;
use binding_rule::exact_configured_ssh_binding;

#[derive(Clone, Eq, PartialEq)]
pub struct CanonicalSshTarget<'a>(&'a str);

const MAX_TARGET_BYTES: usize = 2048;

pub(crate) const MANAGED_SSH_COMMAND: &str = concat!(
    "ssh -F none -oBatchMode=yes -oStrictHostKeyChecking=yes -oUpdateHostKeys=no ",
    "-oClearAllForwardings=yes -oForwardAgent=no -oIdentityFile=none ",
    "-oPasswordAuthentication=no -oKbdInteractiveAuthentication=no -oGSSAPIAuthentication=no ",
    "-oCanonicalizeHostname=no -oVerifyHostKeyDNS=no -oKnownHostsCommand=none ",
    "-oControlMaster=no -oProxyCommand=none -oProxyJump=none",
);

pub(crate) fn impose_configured_ssh_command(command: &mut Command) {
    for (key, _) in std::env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            command.env_remove(key);
        }
    }
    command
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "ssh")
        .env("GIT_SSH_VARIANT", "ssh")
        .env("GIT_SSH_COMMAND", MANAGED_SSH_COMMAND);
}

impl<'a> CanonicalSshTarget<'a> {
    pub fn parse(value: &'a str) -> Option<Self> {
        if value.len() > MAX_TARGET_BYTES {
            return None;
        }
        let (authority, path) = value.strip_prefix("ssh://")?.split_once('/')?;
        let (user, host_and_port) = authority.split_once('@')?;
        let (host, port) = match host_and_port.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (host_and_port, None),
        };
        if !valid_user(user)
            || !valid_host(host)
            || port.is_some_and(|port| !valid_port(port))
            || !valid_path(path)
        {
            return None;
        }
        Some(Self(value))
    }

    pub fn literal(&self) -> &'a str {
        self.0
    }
}

impl GitRepository {
    pub fn configured_ssh_target_matches(
        &self,
        remote: &str,
        exact: &CanonicalSshTarget<'_>,
    ) -> bool {
        if remote.is_empty()
            || !remote
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
            || remote.starts_with('-')
        {
            return false;
        }
        let fetch = explicit_local_value(self, &format!("remote.{remote}.url"));
        let push = explicit_local_value(self, &format!("remote.{remote}.pushurl"));
        let wanted = exact.literal();
        exact_configured_ssh_binding!(
            fetch.is_ok_and(|value| value.as_deref() == Some(wanted)),
            push.is_ok_and(|value| value.as_deref().is_none_or(|value| value == wanted)),
            self.unique_fetch_remote_url(remote).as_deref() == Some(wanted),
            self.unique_push_remote_url(remote).as_deref() == Some(wanted)
        )
    }
}

fn explicit_local_value(repo: &GitRepository, key: &str) -> Result<Option<String>, ()> {
    let output = with_read_only_observation(|| {
        repo.output_bounded(
            [
                "config",
                "--local",
                "--no-includes",
                "--null",
                "--get-all",
                key,
            ],
            4096,
        )
    })
    .map_err(|_| ())?;
    if output.exit_code == Some(1) && output.stdout.is_empty() && output.stderr.is_empty() {
        return Ok(None);
    }
    let bytes = output.stdout.strip_suffix(&[0]).ok_or(())?;
    if !output.success || bytes.is_empty() || bytes.contains(&0) {
        return Err(());
    }
    String::from_utf8(bytes.to_vec()).ok().map(Some).ok_or(())
}

fn valid_user(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && !value.starts_with('-')
        && value.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_')
        })
}

fn valid_host(value: &str) -> bool {
    if let Ok(ipv4) = value.parse::<Ipv4Addr>() {
        return value == ipv4.to_string();
    }
    value.len() <= 253
        && value.rsplit_once('.').is_some_and(|(_, tld)| {
            tld.len() >= 2 && tld.bytes().all(|byte| byte.is_ascii_lowercase())
        })
        && value.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        })
}

fn valid_port(value: &str) -> bool {
    value.parse::<u16>().is_ok_and(|port| {
        port > 0
            && port != 22
            && value.bytes().all(|byte| byte.is_ascii_digit())
            && value == port.to_string()
    })
}

fn valid_path(value: &str) -> bool {
    value.split('/').all(|component| {
        !matches!(component, "" | "." | "..")
            && component
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
    })
}
