use super::*;

pub(super) struct ObservedCompositionIdentity {
    pub(super) identity: CompositionIdentity,
    pub(super) runtime_toolchain_digest: Digest,
}

pub(super) fn observe_composition_identity(
    worktree: &Path,
    input: &CompositionInput,
) -> Option<ObservedCompositionIdentity> {
    let source = git_text(worktree, &["rev-parse", "HEAD^{tree}"])?;
    let lockfiles = git_text(worktree, &["ls-tree", "-r", "--name-only", "HEAD"])?
        .lines()
        .filter(|path| is_lockfile(path))
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let lockfile_digest = digest_paths(worktree, &lockfiles)?;
    let configuration_paths = git_text(worktree, &["ls-tree", "-r", "--name-only", "HEAD"])?
        .lines()
        .filter(|path| is_configuration_file(path))
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let configuration_digest = digest_paths(worktree, &configuration_paths)?;
    let interface_digest = digest_serialized(&input.binding.contract_digests)?;
    let runtime_environment = controlled_command_environment(input.commands.first()?)?;
    let runtime_toolchain_digest =
        observe_runtime_toolchain_digest(worktree, &runtime_environment)?;
    let toolchain = input
        .commands
        .iter()
        .map(|command| {
            let environment = controlled_command_environment(command)?;
            let executable = resolve_executable(worktree, &command.program, &environment)?;
            Some(executable.digest)
        })
        .collect::<Option<Vec<_>>>()?;
    let observed_toolchain_digest = digest_serialized(&(&toolchain, &runtime_toolchain_digest))?;
    let environment_digest = observed_environment_digest(&input.commands)?;
    let generated_paths = input
        .commands
        .iter()
        .flat_map(|command| command.input_paths.iter().cloned())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    Some(ObservedCompositionIdentity {
        identity: CompositionIdentity {
            source_digest: Digest::sha256_bytes(source.as_bytes()),
            dependency_digest: lockfile_digest.clone(),
            interface_digest,
            configuration_digest,
            toolchain_digest: observed_toolchain_digest.clone(),
            lockfile_digest,
            generated_input_digest: digest_paths(worktree, &generated_paths)?,
            environment_digest,
            verifier_digest: observed_toolchain_digest,
            command_digest: composition_commands_digest(&input.commands),
        },
        runtime_toolchain_digest,
    })
}

pub(super) fn observe_runtime_toolchain_digest(
    worktree: &Path,
    environment: &BTreeMap<String, String>,
) -> Option<Digest> {
    let home = environment
        .get("HOME")
        .or_else(|| environment.get("USERPROFILE"))?;
    let home = fs::canonicalize(home).ok()?;
    if !home.is_dir() {
        return None;
    }

    let mut cargo_configuration = Vec::new();
    let cargo_home = environment.get("CARGO_HOME").map(PathBuf::from);
    let (cargo_configuration_root, cargo_configuration_paths) = if let Some(cargo_home) = cargo_home
    {
        let metadata = fs::symlink_metadata(&cargo_home).ok()?;
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            return None;
        }
        (
            fs::canonicalize(&cargo_home).ok()?,
            ["config", "config.toml"],
        )
    } else {
        (home.clone(), [".cargo/config", ".cargo/config.toml"])
    };
    for path in cargo_configuration_paths {
        let bytes = read_optional_regular_file_beneath(&cargo_configuration_root, Path::new(path))?;
        cargo_configuration.push((path, bytes.as_deref().map(Digest::sha256_bytes)));
    }

    let workspace_channel = read_workspace_toolchain_channel(worktree)?;
    let rustup_home = environment
        .get("RUSTUP_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".rustup"));
    let rustup_metadata = match fs::symlink_metadata(&rustup_home) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            if workspace_channel.is_some() {
                return None;
            }
            return digest_serialized(&("no-rustup-install", cargo_configuration));
        }
        Err(_) => return None,
    };
    if rustup_metadata.file_type().is_symlink() || !rustup_metadata.is_dir() {
        return None;
    }

    let rustup_home = fs::canonicalize(rustup_home).ok()?;
    let settings = read_regular_file_beneath(&rustup_home, Path::new("settings.toml"))?;
    let rustup_settings = parse_rustup_settings(&settings)?;
    let requested_channel = workspace_channel.unwrap_or(rustup_settings.default_toolchain);
    if !is_safe_toolchain_channel(&requested_channel) {
        return None;
    }

    let host_qualified_channel = rustup_toolchain_name_for_host(
        &requested_channel,
        rustup_settings.default_host_tuple.as_deref(),
    )?;
    let installed_toolchain =
        resolve_rustup_toolchain_directory(&rustup_home, &host_qualified_channel)?;
    let toolchain_root = PathBuf::from("toolchains").join(&installed_toolchain);
    let bin_root = toolchain_root.join("bin");
    let rustlib_root = toolchain_root.join("lib/rustlib");
    if !require_real_directory_beneath(&rustup_home, &bin_root)?
        || !require_real_directory_beneath(&rustup_home, &rustlib_root)?
    {
        return None;
    }

    let mut installed_files = Vec::new();
    let bin_path = rustup_home.join(&bin_root);
    let mut bin_entries = fs::read_dir(&bin_path)
        .ok()?
        .map(|entry| entry.ok())
        .collect::<Option<Vec<_>>>()?;
    bin_entries.sort_by_key(|entry| entry.file_name());
    if bin_entries.is_empty() {
        return None;
    }
    for entry in bin_entries {
        let file_type = entry.file_type().ok()?;
        if file_type.is_symlink() || !file_type.is_file() {
            return None;
        }
        let name = entry.file_name().into_string().ok()?;
        let relative = bin_root.join(&name);
        let bytes = read_regular_file_beneath(&rustup_home, &relative)?;
        installed_files.push((
            relative.to_string_lossy().into_owned(),
            Digest::sha256_bytes(&bytes),
        ));
    }

    let rustlib_path = rustup_home.join(&rustlib_root);
    let mut rustlib_entries = fs::read_dir(&rustlib_path)
        .ok()?
        .map(|entry| entry.ok())
        .collect::<Option<Vec<_>>>()?;
    rustlib_entries.sort_by_key(|entry| entry.file_name());
    let mut has_components = false;
    let mut has_manifest = false;
    for entry in rustlib_entries {
        let file_type = entry.file_type().ok()?;
        if file_type.is_dir() {
            continue;
        }
        if file_type.is_symlink() || !file_type.is_file() {
            return None;
        }
        let name = entry.file_name().into_string().ok()?;
        if name == "components" {
            has_components = true;
        }
        if name.starts_with("manifest-") {
            has_manifest = true;
        }
        let relative = rustlib_root.join(&name);
        let bytes = read_regular_file_beneath(&rustup_home, &relative)?;
        installed_files.push((
            relative.to_string_lossy().into_owned(),
            Digest::sha256_bytes(&bytes),
        ));
    }
    if !has_components || !has_manifest {
        return None;
    }

    let settings_digest = Digest::sha256_bytes(&settings);
    digest_serialized(&(
        "rustup-toolchain-v1",
        cargo_configuration,
        settings_digest,
        requested_channel,
        installed_toolchain,
        installed_files,
    ))
}

pub(super) fn read_optional_regular_file_beneath(
    root: &Path,
    relative: &Path,
) -> Option<Option<Vec<u8>>> {
    match fs::symlink_metadata(root.join(relative)) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() || !metadata.is_file() {
                return None;
            }
            read_regular_file_beneath(root, relative).map(Some)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(None),
        Err(_) => None,
    }
}

pub(super) fn read_workspace_toolchain_channel(worktree: &Path) -> Option<Option<String>> {
    let toml = read_optional_regular_file_beneath(worktree, Path::new("rust-toolchain.toml"))?;
    let plain = read_optional_regular_file_beneath(worktree, Path::new("rust-toolchain"))?;
    match (toml, plain) {
        (Some(toml), Some(plain)) => {
            let toml = parse_toolchain_toml_channel(&toml)?;
            let plain = parse_toolchain_file_channel(&plain)?;
            if toml == plain {
                Some(Some(toml))
            } else {
                None
            }
        }
        (Some(toml), None) => Some(Some(parse_toolchain_toml_channel(&toml)?)),
        (None, Some(plain)) => Some(Some(parse_toolchain_file_channel(&plain)?)),
        (None, None) => Some(None),
    }
}

pub(super) fn parse_toolchain_toml_channel(bytes: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mut section = "";
    let mut channel = None;
    for raw_line in text.lines() {
        let line = strip_toml_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line.strip_prefix('[')?.strip_suffix(']')?.trim();
            continue;
        }
        if section != "toolchain" {
            continue;
        }
        let (key, value) = line.split_once('=')?;
        if key.trim() == "channel" {
            if channel.is_some() {
                return None;
            }
            channel = Some(parse_toml_channel_string(value.trim())?);
        }
    }
    channel
}

pub(super) fn parse_toolchain_file_channel(bytes: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mut channel = None;
    for raw_line in text.lines() {
        let line = strip_toml_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        if channel.is_some() {
            return None;
        }
        channel = Some(line.to_owned());
    }
    let channel = channel?;
    is_safe_toolchain_channel(&channel).then_some(channel)
}

pub(super) struct RustupSettings {
    pub(super) default_toolchain: String,
    pub(super) default_host_tuple: Option<String>,
}

#[cfg(test)]
pub(super) fn parse_rustup_default_toolchain(bytes: &[u8]) -> Option<String> {
    parse_rustup_settings(bytes).map(|settings| settings.default_toolchain)
}

pub(super) fn parse_rustup_settings(bytes: &[u8]) -> Option<RustupSettings> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mut section = "";
    let mut default_channel = None;
    let mut default_host_tuple = None;
    let mut seen_keys = BTreeSet::new();
    let mut overrides_seen = false;
    for raw_line in text.lines() {
        let line = strip_toml_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line.strip_prefix('[')?.strip_suffix(']')?.trim();
            if section != "overrides" || overrides_seen {
                return None;
            }
            overrides_seen = true;
            continue;
        }
        if section == "overrides" {
            return None;
        }
        let (key, value) = line.split_once('=')?;
        let key = key.trim();
        if !seen_keys.insert(key.to_owned()) {
            return None;
        }
        match key {
            "default_toolchain" => {
                if default_channel.is_some() {
                    return None;
                }
                default_channel = Some(parse_toml_channel_string(value.trim())?);
            }
            "default_host_tuple" | "default_host_triple" => {
                if default_host_tuple.is_some() {
                    return None;
                }
                default_host_tuple = Some(parse_toml_host_tuple(value.trim())?);
            }
            "profile" => {
                parse_toml_channel_string(value.trim())?;
            }
            "version" => {
                let value = value.trim();
                if value.parse::<u64>().is_err() {
                    parse_toml_channel_string(value)?;
                }
            }
            _ => return None,
        }
    }
    let channel = default_channel?;
    if !is_safe_toolchain_channel(&channel)
        || default_host_tuple
            .as_ref()
            .is_some_and(|host| !is_valid_rustup_host_tuple(host))
    {
        return None;
    }
    Some(RustupSettings {
        default_toolchain: channel,
        default_host_tuple,
    })
}

pub(super) fn parse_toml_host_tuple(value: &str) -> Option<String> {
    let host = parse_toml_channel_string(value)?;
    is_valid_rustup_host_tuple(&host).then_some(host)
}

pub(super) fn is_valid_rustup_host_tuple(host: &str) -> bool {
    let components = host.split('-').collect::<Vec<_>>();
    components.len() >= 3
        && matches!(
            components[2],
            "aix"
                | "android"
                | "darwin"
                | "dragonfly"
                | "emscripten"
                | "freebsd"
                | "fuchsia"
                | "haiku"
                | "hermit"
                | "hurd"
                | "illumos"
                | "ios"
                | "linux"
                | "macos"
                | "netbsd"
                | "none"
                | "nto"
                | "openbsd"
                | "psp"
                | "redox"
                | "solaris"
                | "tvos"
                | "uefi"
                | "vita"
                | "visionos"
                | "vxworks"
                | "wasi"
                | "wasip1"
                | "wasip2"
                | "watchos"
                | "windows"
        )
        && components.iter().all(|component| {
            !component.is_empty()
                && *component != "."
                && *component != ".."
                && component
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        })
}

pub(super) fn rustup_toolchain_name_for_host(
    channel: &str,
    default_host_tuple: Option<&str>,
) -> Option<String> {
    if !is_safe_toolchain_channel(channel) {
        return None;
    }
    if rustup_toolchain_host_suffix(channel).is_some() {
        return Some(channel.to_owned());
    }
    let default_host_tuple = default_host_tuple?;
    if !is_valid_rustup_host_tuple(default_host_tuple) {
        return None;
    }
    Some(format!("{channel}-{default_host_tuple}"))
}

pub(super) fn rustup_toolchain_host_suffix(channel: &str) -> Option<&str> {
    channel
        .match_indices('-')
        .map(|(index, _)| &channel[index + 1..])
        .find(|suffix| is_valid_rustup_host_tuple(suffix))
}

pub(super) fn parse_toml_channel_string(value: &str) -> Option<String> {
    let value = value.strip_prefix('"')?;
    let end = value.find('"')?;
    if !value[end + 1..].trim().is_empty() {
        return None;
    }
    let channel = value[..end].to_owned();
    is_safe_toolchain_channel(&channel).then_some(channel)
}

pub(super) fn strip_toml_comment(line: &str) -> &str {
    let mut quoted = false;
    let mut escaped = false;
    for (index, character) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if quoted && character == '\\' {
            escaped = true;
            continue;
        }
        if character == '"' {
            quoted = !quoted;
        } else if character == '#' && !quoted {
            return &line[..index];
        }
    }
    line
}

pub(super) fn is_safe_toolchain_channel(channel: &str) -> bool {
    !channel.is_empty()
        && channel != "."
        && channel != ".."
        && channel
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'+' | b'-' | b'_'))
}

pub(super) fn resolve_rustup_toolchain_directory(
    rustup_home: &Path,
    channel: &str,
) -> Option<String> {
    let toolchains = Path::new("toolchains");
    if !require_real_directory_beneath(rustup_home, toolchains)? {
        return None;
    }
    if !is_safe_toolchain_channel(channel) {
        return None;
    }
    let relative = toolchains.join(channel);
    require_real_directory_beneath(rustup_home, &relative)?.then(|| channel.to_owned())
}

pub(super) fn require_real_directory_beneath(root: &Path, relative: &Path) -> Option<bool> {
    let components = relative
        .components()
        .map(|component| match component {
            Component::Normal(value) => Some(value),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    if components.is_empty() {
        return None;
    }
    let mut path = root.to_path_buf();
    for component in components {
        path.push(component);
        match fs::symlink_metadata(&path) {
            Ok(metadata) if !metadata.file_type().is_symlink() && metadata.is_dir() => {}
            Ok(_) => return None,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Some(false),
            Err(_) => return None,
        }
    }
    Some(true)
}

pub(super) fn observed_node_identity(
    worktree: &Path,
    input: &CompositionInput,
    command: &CompositionCommand,
    execution_records: &[CompositionExecutionRecord],
    executable: &ResolvedExecutable,
    environment: &BTreeMap<String, String>,
    runtime_toolchain_digest: Option<&Digest>,
) -> Option<Digest> {
    let runtime_toolchain_digest = runtime_toolchain_digest?;
    let dependencies = command
        .depends_on
        .iter()
        .map(|dependency| {
            let record = execution_records.iter().find(|record| {
                record.node_id == *dependency
                    && record.passed
                    && !record.timed_out
                    && (record.spawned || record.reused)
            })?;
            Some((dependency, &record.identity_digest, &record.output_digest))
        })
        .collect::<Option<Vec<_>>>()?;
    let observed_paths = deterministic_command_read_paths(command, &executable.identity_path)?;
    let mut input_paths = command.input_paths.clone();
    input_paths.extend(observed_paths);
    input_paths.sort();
    input_paths.dedup();
    let paths_digest = digest_paths(worktree, &input_paths)?;
    let environment = digest_serialized(environment)?;
    let bytes = serde_json::to_vec(&(
        &command.node_id,
        &command.program,
        &command.args,
        &command.depends_on,
        dependencies,
        &command.environment,
        &command.covered_scenarios,
        &command.covered_constraints,
        input.timeout_seconds,
        &input.binding.target_branch,
        &input.binding.participant_work_items,
        &input.binding.contract_digests,
        &executable.digest,
        runtime_toolchain_digest,
        paths_digest,
        environment,
    ))
    .ok()?;
    Some(Digest::sha256_bytes(&bytes))
}

pub(super) fn deterministic_command_read_paths(
    command: &CompositionCommand,
    executable: &Path,
) -> Option<Vec<String>> {
    if !is_system_utility(executable) {
        return None;
    }
    match command.program.as_str() {
        "true" | "false" | "env" if command.args.is_empty() => Some(Vec::new()),
        "cat"
            if !command.args.is_empty()
                && command.args.iter().all(|argument| {
                    let path = Path::new(argument);
                    !argument.starts_with('-')
                        && !path.is_absolute()
                        && !path.as_os_str().is_empty()
                        && path
                            .components()
                            .all(|component| matches!(component, Component::Normal(_)))
                }) =>
        {
            Some(command.args.clone())
        }
        _ => None,
    }
}

pub(super) fn is_system_utility(executable: &Path) -> bool {
    #[cfg(unix)]
    {
        executable.starts_with("/bin") || executable.starts_with("/usr/bin")
    }
    #[cfg(not(unix))]
    {
        let _ = executable;
        false
    }
}

pub(super) fn digest_paths(root: &Path, paths: &[String]) -> Option<Digest> {
    let mut observed = Vec::new();
    for value in paths {
        let path = Path::new(value);
        if path.is_absolute()
            || path
                .components()
                .any(|component| !matches!(component, Component::Normal(_)))
            || path.as_os_str().is_empty()
        {
            return None;
        }
        let bytes = read_regular_file_beneath(root, path)?;
        observed.push((value, Digest::sha256_bytes(&bytes)));
    }
    digest_serialized(&observed)
}

pub(super) fn read_regular_file_beneath(root: &Path, relative: &Path) -> Option<Vec<u8>> {
    read_regular_file_beneath_with_interleave(root, relative, |_| {})
}

pub(super) fn read_regular_file_beneath_with_interleave<F>(
    root: &Path,
    relative: &Path,
    after_open: F,
) -> Option<Vec<u8>>
where
    F: FnOnce(&mut File),
{
    #[cfg(unix)]
    {
        use std::os::fd::{AsRawFd, FromRawFd};
        use std::os::unix::ffi::OsStrExt;

        let root = fs::canonicalize(root).ok()?;
        let root_handle = File::open(&root).ok()?;
        if !root_handle.metadata().ok()?.is_dir() {
            return None;
        }
        let components = relative
            .components()
            .map(|component| match component {
                Component::Normal(value) => Some(value),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()?;
        if components.is_empty() {
            return None;
        }
        let mut directories = vec![root_handle];
        for component in &components[..components.len() - 1] {
            let name = CString::new(component.as_bytes()).ok()?;
            let descriptor = unsafe {
                libc::openat(
                    directories.last()?.as_raw_fd(),
                    name.as_ptr(),
                    libc::O_RDONLY | libc::O_CLOEXEC | libc::O_DIRECTORY | libc::O_NOFOLLOW,
                )
            };
            if descriptor < 0 {
                return None;
            }
            let directory = unsafe { File::from_raw_fd(descriptor) };
            if !directory.metadata().ok()?.is_dir() {
                return None;
            }
            directories.push(directory);
        }
        let name = CString::new(components.last()?.as_bytes()).ok()?;
        let descriptor = unsafe {
            libc::openat(
                directories.last()?.as_raw_fd(),
                name.as_ptr(),
                libc::O_RDONLY | libc::O_CLOEXEC | libc::O_NOFOLLOW | libc::O_NONBLOCK,
            )
        };
        if descriptor < 0 {
            return None;
        }
        let mut file = unsafe { File::from_raw_fd(descriptor) };
        if !file.metadata().ok()?.is_file() {
            return None;
        }
        if !read_set_handles_still_match_paths(&root, &components, &directories, &file) {
            return None;
        }
        let mutation_observer = ReadSetMutationObserver::start(&directories)?;
        if !mutation_observer.verify_unchanged() {
            return None;
        }
        after_open(&mut file);
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).ok()?;
        (mutation_observer.verify_unchanged()
            && read_set_handles_still_match_paths(&root, &components, &directories, &file))
        .then_some(bytes)
    }
    #[cfg(not(unix))]
    {
        let _ = (root, relative, after_open);
        None
    }
}

#[cfg(target_os = "linux")]
pub(super) struct ReadSetMutationObserver {
    pub(super) instance: std::os::fd::OwnedFd,
    pub(super) _directories: Vec<File>,
}

#[cfg(target_os = "linux")]
impl ReadSetMutationObserver {
    pub(super) fn start(directories: &[File]) -> Option<Self> {
        use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

        let raw_instance = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
        if raw_instance < 0 {
            return None;
        }
        let instance = unsafe { OwnedFd::from_raw_fd(raw_instance) };
        let mut retained = Vec::with_capacity(directories.len());
        for directory in directories {
            let handle = directory.try_clone().ok()?;
            let descriptor_path =
                std::ffi::CString::new(format!("/proc/self/fd/{}", handle.as_raw_fd())).ok()?;
            let mask = libc::IN_MOVE_SELF | libc::IN_DELETE_SELF | libc::IN_UNMOUNT;
            if unsafe {
                libc::inotify_add_watch(instance.as_raw_fd(), descriptor_path.as_ptr(), mask)
            } < 0
            {
                return None;
            }
            retained.push(handle);
        }
        Some(Self {
            instance,
            _directories: retained,
        })
    }

    pub(super) fn verify_unchanged(&self) -> bool {
        use std::os::fd::AsRawFd;

        let mut buffer = [0_u8; 4096];
        loop {
            let count = unsafe {
                libc::read(
                    self.instance.as_raw_fd(),
                    buffer.as_mut_ptr().cast(),
                    buffer.len(),
                )
            };
            if count < 0 {
                let error = std::io::Error::last_os_error();
                if error.kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                return error.kind() == std::io::ErrorKind::WouldBlock;
            }
            return false;
        }
    }
}

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly"
))]
pub(super) struct ReadSetMutationObserver {
    pub(super) queue: std::os::fd::OwnedFd,
    pub(super) _directories: Vec<File>,
}

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly"
))]
impl ReadSetMutationObserver {
    pub(super) fn start(directories: &[File]) -> Option<Self> {
        use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

        let raw_queue = unsafe { libc::kqueue() };
        if raw_queue < 0 {
            return None;
        }
        let queue = unsafe { OwnedFd::from_raw_fd(raw_queue) };
        let mut retained = Vec::with_capacity(directories.len());
        for directory in directories {
            let handle = directory.try_clone().ok()?;
            let mut change: libc::kevent = unsafe { std::mem::zeroed() };
            change.ident = handle.as_raw_fd() as libc::uintptr_t;
            change.filter = libc::EVFILT_VNODE;
            change.flags = libc::EV_ADD | libc::EV_CLEAR;
            change.fflags = libc::NOTE_RENAME | libc::NOTE_DELETE;
            if unsafe {
                libc::kevent(
                    queue.as_raw_fd(),
                    &change,
                    1,
                    std::ptr::null_mut(),
                    0,
                    std::ptr::null(),
                )
            } < 0
            {
                return None;
            }
            retained.push(handle);
        }
        Some(Self {
            queue,
            _directories: retained,
        })
    }

    pub(super) fn verify_unchanged(&self) -> bool {
        use std::os::fd::AsRawFd;

        let mut event: libc::kevent = unsafe { std::mem::zeroed() };
        let timeout = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        loop {
            let result = unsafe {
                libc::kevent(
                    self.queue.as_raw_fd(),
                    std::ptr::null(),
                    0,
                    &mut event,
                    1,
                    &timeout,
                )
            };
            if result < 0 {
                if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                return false;
            }
            return result == 0;
        }
    }
}

#[cfg(all(
    unix,
    not(any(
        target_os = "linux",
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    ))
))]
pub(super) struct ReadSetMutationObserver;

#[cfg(all(
    unix,
    not(any(
        target_os = "linux",
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    ))
))]
impl ReadSetMutationObserver {
    pub(super) fn start(_directories: &[File]) -> Option<Self> {
        None
    }

    pub(super) fn verify_unchanged(&self) -> bool {
        false
    }
}

#[cfg(unix)]
pub(super) fn read_set_handles_still_match_paths(
    canonical_root: &Path,
    components: &[&std::ffi::OsStr],
    directories: &[File],
    opened_file: &File,
) -> bool {
    use std::os::unix::fs::MetadataExt;

    let Some(root_handle) = directories.first() else {
        return false;
    };
    let Ok(root_path) = fs::canonicalize(canonical_root) else {
        return false;
    };
    let Ok(root_display) = File::open(&root_path) else {
        return false;
    };
    let Ok(root_metadata) = root_handle.metadata() else {
        return false;
    };
    let Ok(root_display_metadata) = root_display.metadata() else {
        return false;
    };
    if !root_metadata.is_dir()
        || !root_display_metadata.is_dir()
        || root_metadata.dev() != root_display_metadata.dev()
        || root_metadata.ino() != root_display_metadata.ino()
        || directories.len() != components.len()
    {
        return false;
    }

    let mut display = root_path.clone();
    for (index, component) in components[..components.len() - 1].iter().enumerate() {
        display.push(component);
        let Ok(canonical) = fs::canonicalize(&display) else {
            return false;
        };
        if !canonical.starts_with(&root_path) {
            return false;
        }
        let Ok(displayed_directory) = File::open(&display) else {
            return false;
        };
        let Ok(opened_metadata) = directories[index + 1].metadata() else {
            return false;
        };
        let Ok(displayed_metadata) = displayed_directory.metadata() else {
            return false;
        };
        if !opened_metadata.is_dir()
            || !displayed_metadata.is_dir()
            || opened_metadata.dev() != displayed_metadata.dev()
            || opened_metadata.ino() != displayed_metadata.ino()
        {
            return false;
        }
    }

    let Some(leaf) = components.last() else {
        return false;
    };
    display.push(leaf);
    let Ok(canonical_file) = fs::canonicalize(&display) else {
        return false;
    };
    if !canonical_file.starts_with(&root_path) {
        return false;
    }
    let Ok(path_metadata) = fs::symlink_metadata(&display) else {
        return false;
    };
    if path_metadata.file_type().is_symlink() || !path_metadata.is_file() {
        return false;
    }
    let Ok(displayed_file) = File::open(&display) else {
        return false;
    };
    let Ok(opened_metadata) = opened_file.metadata() else {
        return false;
    };
    let Ok(displayed_metadata) = displayed_file.metadata() else {
        return false;
    };
    opened_metadata.is_file()
        && displayed_metadata.is_file()
        && opened_metadata.dev() == displayed_metadata.dev()
        && opened_metadata.ino() == displayed_metadata.ino()
}

pub(super) fn observed_environment_digest(commands: &[CompositionCommand]) -> Option<Digest> {
    let environments = commands
        .iter()
        .map(|command| Some((&command.node_id, controlled_command_environment(command)?)))
        .collect::<Option<Vec<_>>>()?;
    digest_serialized(&environments)
}

#[derive(Clone, Debug)]
pub(super) struct ResolvedExecutable {
    pub(super) launch_path: PathBuf,
    pub(super) identity_path: PathBuf,
    pub(super) digest: Digest,
}

pub(super) fn resolve_executable(
    worktree: &Path,
    program: &str,
    environment: &BTreeMap<String, String>,
) -> Option<ResolvedExecutable> {
    let program_path = Path::new(program);
    let candidate = if program_path.is_absolute() {
        program_path.to_path_buf()
    } else if program_path.components().count() > 1 {
        worktree.join(program_path)
    } else {
        let path = OsString::from(environment.get("PATH")?);
        let directories = std::env::split_paths(&path).collect::<Vec<_>>();
        if directories.iter().any(|directory| !directory.is_absolute()) {
            return None;
        }
        directories
            .into_iter()
            .flat_map(|directory| executable_candidates(&directory, program))
            .find(|path| is_executable_file(path))?
    };
    if !is_executable_file(&candidate) {
        return None;
    }
    let identity_path = fs::canonicalize(&candidate).ok()?;
    let canonical_worktree = fs::canonicalize(worktree).ok()?;
    let trusted_roots = trusted_executable_directories();
    let inside_worktree = path_is_within(&canonical_worktree, &identity_path);
    let inside_trusted_root = trusted_roots
        .iter()
        .any(|directory| path_is_within(directory, &identity_path));
    if !inside_worktree && !inside_trusted_root {
        return None;
    }
    let digest = digest_executable(&identity_path)?;
    Some(ResolvedExecutable {
        launch_path: candidate,
        identity_path,
        digest,
    })
}

pub(super) fn executable_candidates(directory: &Path, program: &str) -> Vec<PathBuf> {
    let candidate = directory.join(program);
    #[cfg(windows)]
    if candidate.extension().is_none() {
        return vec![
            candidate.with_extension("exe"),
            candidate.with_extension("com"),
        ];
    }
    vec![candidate]
}

pub(super) fn is_executable_file(path: &Path) -> bool {
    let Ok(metadata) = fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    let is_executable = {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    };
    #[cfg(not(unix))]
    let is_executable = true;
    metadata.is_file() && is_executable
}

pub(super) fn trusted_executable_directories() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    #[cfg(unix)]
    {
        if let Some(home) = std::env::var_os("HOME") {
            candidates.push(PathBuf::from(home).join(".cargo/bin"));
        }
        if let Some(cargo_home) = std::env::var_os("CARGO_HOME") {
            let cargo_home = PathBuf::from(cargo_home);
            if cargo_home.is_absolute() {
                candidates.push(cargo_home.join("bin"));
            }
        }
        candidates.extend(
            [
                "/usr/bin",
                "/bin",
                "/usr/local/bin",
                "/opt/homebrew/bin",
                "/opt/local/bin",
            ]
            .into_iter()
            .map(PathBuf::from),
        );
    }
    #[cfg(windows)]
    {
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            candidates.push(PathBuf::from(profile).join(".cargo/bin"));
        }
        if let Some(system_root) = std::env::var_os("SystemRoot") {
            candidates.push(
                PathBuf::from(&system_root)
                    .join("System32")
                    .join("WindowsPowerShell")
                    .join("v1.0"),
            );
            candidates.push(PathBuf::from(&system_root).join("System32"));
            candidates.push(PathBuf::from(system_root));
        }
    }
    let mut result = Vec::new();
    for candidate in candidates {
        if let Ok(directory) = fs::canonicalize(candidate)
            && directory.is_dir()
            && !result.contains(&directory)
        {
            result.push(directory);
        }
    }
    result
}

pub(super) fn controlled_command_environment(
    command: &CompositionCommand,
) -> Option<BTreeMap<String, String>> {
    if command
        .environment
        .keys()
        .any(|key| is_runtime_controlled_environment_key(key))
    {
        return None;
    }
    let directories = trusted_executable_directories();
    if directories.is_empty() {
        return None;
    }
    let mut environment = BTreeMap::new();
    environment.insert(
        "PATH".into(),
        std::env::join_paths(&directories)
            .ok()?
            .into_string()
            .ok()?,
    );
    #[cfg(unix)]
    if let Some(home) = std::env::var_os("HOME") {
        let home = fs::canonicalize(home).ok()?;
        environment.insert("HOME".into(), home.to_string_lossy().into_owned());
    }
    for key in ["CARGO_HOME", "RUSTUP_HOME"] {
        if let Some(directory) = std::env::var_os(key) {
            let directory = PathBuf::from(directory);
            if !directory.is_absolute() {
                return None;
            }
            let metadata = fs::symlink_metadata(&directory).ok()?;
            if metadata.file_type().is_symlink() || !metadata.is_dir() {
                return None;
            }
            let directory = fs::canonicalize(directory).ok()?;
            environment.insert(key.into(), directory.to_string_lossy().into_owned());
        }
    }
    #[cfg(windows)]
    {
        let system_root = fs::canonicalize(std::env::var_os("SystemRoot")?).ok()?;
        environment.insert(
            "SystemRoot".into(),
            system_root.to_string_lossy().into_owned(),
        );
        environment.insert("WINDIR".into(), system_root.to_string_lossy().into_owned());
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            let profile = fs::canonicalize(profile).ok()?;
            environment.insert("USERPROFILE".into(), profile.to_string_lossy().into_owned());
        }
    }
    let temporary = fs::canonicalize(std::env::temp_dir()).ok()?;
    #[cfg(unix)]
    environment.insert("TMPDIR".into(), temporary.to_string_lossy().into_owned());
    #[cfg(windows)]
    {
        environment.insert("TEMP".into(), temporary.to_string_lossy().into_owned());
        environment.insert("TMP".into(), temporary.to_string_lossy().into_owned());
    }
    environment.insert("LANG".into(), "C".into());
    environment.insert("LC_ALL".into(), "C".into());
    environment.extend(command.environment.clone());
    Some(environment)
}

pub(super) fn is_runtime_controlled_environment_key(key: &str) -> bool {
    let key = key.to_ascii_uppercase();
    matches!(
        key.as_str(),
        "PATH"
            | "HOME"
            | "USERPROFILE"
            | "SYSTEMROOT"
            | "WINDIR"
            | "CARGO_HOME"
            | "RUSTUP_HOME"
            | "RUSTUP_TOOLCHAIN"
            | "RUSTC"
            | "RUSTDOC"
            | "RUSTFLAGS"
            | "CARGO_ENCODED_RUSTFLAGS"
            | "CARGO_BUILD_TARGET"
            | "CARGO_TARGET_DIR"
            | "RUSTC_WRAPPER"
            | "RUSTC_WORKSPACE_WRAPPER"
            | "RUSTC_BOOTSTRAP"
            | "DYLD_INSERT_LIBRARIES"
            | "DYLD_LIBRARY_PATH"
            | "DYLD_FRAMEWORK_PATH"
            | "LD_PRELOAD"
            | "LD_LIBRARY_PATH"
            | "LIBPATH"
            | "SHLIB_PATH"
    ) || key.starts_with("DYLD_")
        || key.starts_with("LD_")
}

pub(super) fn digest_executable(executable: &Path) -> Option<Digest> {
    let bytes = fs::read(executable).ok()?;
    Some(Digest::sha256_bytes(&bytes))
}

pub(super) fn is_lockfile(path: &str) -> bool {
    let name = Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    matches!(
        name,
        "Cargo.lock"
            | "package-lock.json"
            | "pnpm-lock.yaml"
            | "yarn.lock"
            | "poetry.lock"
            | "uv.lock"
            | "Gemfile.lock"
            | "go.sum"
    )
}

pub(super) fn is_configuration_file(path: &str) -> bool {
    let path = Path::new(path);
    matches!(
        path.file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default(),
        "Cargo.toml" | "rust-toolchain" | "rust-toolchain.toml" | "Makefile" | "Dockerfile"
    ) || matches!(path.to_str(), Some(".cargo/config" | ".cargo/config.toml"))
}

pub(super) fn git_text(root: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout)
        .ok()
        .map(|value| value.trim().to_owned())
}

pub(super) fn digest_serialized(value: &impl Serialize) -> Option<Digest> {
    Some(Digest::sha256_bytes(&serde_json::to_vec(value).ok()?))
}
