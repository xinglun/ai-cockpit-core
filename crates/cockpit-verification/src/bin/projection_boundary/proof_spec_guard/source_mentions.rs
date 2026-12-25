use super::*;
use proc_macro2::{TokenStream, TokenTree};
use std::collections::{BTreeSet, VecDeque};

type AliasEdges = BTreeMap<String, BTreeSet<String>>;

fn name(ident: &proc_macro2::Ident) -> String {
    let name = ident.to_string();
    name.strip_prefix("r#").unwrap_or(&name).to_owned()
}

fn visit_names(stream: TokenStream, found: &mut BTreeSet<String>) {
    for token in stream {
        match token {
            TokenTree::Group(group) => visit_names(group.stream(), found),
            TokenTree::Ident(ident) => {
                found.insert(name(&ident));
            }
            _ => {}
        }
    }
}

fn add_alias(aliases: &mut AliasEdges, original: String, alias: String) {
    if original != alias && alias != "_" {
        aliases.entry(original).or_default().insert(alias);
    }
}

fn visit_use_aliases(tokens: &[TokenTree], aliases: &mut AliasEdges) {
    for window in tokens.windows(3) {
        if let [
            TokenTree::Ident(original),
            TokenTree::Ident(rename),
            TokenTree::Ident(alias),
        ] = window
            && rename == "as"
        {
            add_alias(aliases, name(original), name(alias));
        }
    }
    for token in tokens {
        if let TokenTree::Group(group) = token {
            visit_use_aliases(&group.stream().into_iter().collect::<Vec<_>>(), aliases);
        }
    }
}

fn visit_aliases(
    stream: TokenStream,
    aliases: &mut AliasEdges,
    macro_names: &mut BTreeSet<String>,
) {
    let tokens: Vec<_> = stream.into_iter().collect();
    for (index, token) in tokens.iter().enumerate() {
        match token {
            TokenTree::Ident(ident) if ident == "use" => {
                let tail = &tokens[index + 1..];
                let end = tail
                    .iter()
                    .position(
                        |token| matches!(token, TokenTree::Punct(punct) if punct.as_char() == ';'),
                    )
                    .unwrap_or(tail.len());
                visit_use_aliases(&tail[..end], aliases);
            }
            TokenTree::Ident(ident) if ident == "macro_rules" => {
                if let [
                    TokenTree::Punct(bang),
                    TokenTree::Ident(wrapper),
                    TokenTree::Group(body),
                    ..,
                ] = &tokens[index + 1..]
                    && bang.as_char() == '!'
                {
                    let wrapper = name(wrapper);
                    macro_names.insert(wrapper.clone());
                    let mut referenced = BTreeSet::new();
                    visit_names(body.stream(), &mut referenced);
                    for original in referenced {
                        add_alias(aliases, original, wrapper.clone());
                    }
                }
            }
            TokenTree::Group(group) => visit_aliases(group.stream(), aliases, macro_names),
            _ => {}
        }
    }
}

fn expand_alias_owners(owners: &mut BTreeMap<String, BTreeSet<String>>, aliases: &AliasEdges) {
    let mut pending: VecDeque<_> = owners
        .iter()
        .flat_map(|(name, roots)| roots.iter().map(move |root| (name.clone(), root.clone())))
        .collect();
    while let Some((name, root)) = pending.pop_front() {
        if let Some(renamed) = aliases.get(&name) {
            for alias in renamed {
                if owners
                    .entry(alias.clone())
                    .or_default()
                    .insert(root.clone())
                {
                    pending.push_back((alias.clone(), root.clone()));
                }
            }
        }
    }
}

struct SourceMention {
    relative: String,
    digest: String,
    names: BTreeSet<String>,
}

fn is_rust_source(path: &Path) -> bool {
    path.extension()
        .and_then(|value| value.to_str())
        .is_some_and(|suffix| suffix.eq_ignore_ascii_case("rs"))
}

fn is_generated_target(path: &Path) -> bool {
    const CACHE_SIGNATURE: &[u8] = b"Signature: 8a477f597d28d172789f06886806bc55";
    if path.file_name().and_then(|name| name.to_str()) != Some("target") {
        return false;
    }
    let marker = path.join("CACHEDIR.TAG");
    let Some(parent) = path.parent() else {
        return false;
    };
    fs::symlink_metadata(parent.join("Cargo.toml")).is_ok_and(|meta| meta.is_file())
        && fs::symlink_metadata(&marker).is_ok_and(|meta| meta.is_file() && meta.len() < 1024)
        && fs::read(marker).is_ok_and(|bytes| bytes.starts_with(CACHE_SIGNATURE))
}

fn source_files(
    directory: &Path,
    files: &mut Vec<std::path::PathBuf>,
    full_repository: bool,
) -> Result<(), String> {
    if directory
        .canonicalize()
        .map_err(|error| error.to_string())?
        != directory
    {
        return Err(format!(
            "aliased directory in production source census: {}",
            directory.display()
        ));
    }
    for entry in super::super::entries(directory)? {
        let path = entry.path();
        let kind = entry.file_type().map_err(|error| error.to_string())?;
        if entry.file_name().to_str() == Some(".git")
            || (entry.file_name().to_str() == Some("target") && !full_repository)
            || (kind.is_dir() && full_repository && is_generated_target(&path))
        {
            continue;
        }
        if kind.is_dir() {
            source_files(&path, files, full_repository)?;
        } else if !kind.is_file() {
            return Err(format!(
                "nonregular source census entry: {}",
                path.display()
            ));
        } else if is_rust_source(&path) {
            files.push(path);
        }
    }
    Ok(())
}

fn include_tracked_rust_inputs(
    repository: &Path,
    files: &mut Vec<std::path::PathBuf>,
) -> Result<(), String> {
    match fs::symlink_metadata(repository.join(".git")) {
        Ok(meta) if meta.is_file() || meta.is_dir() => {}
        Ok(_) => return Err("nonregular Git metadata in repository source census".into()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.to_string()),
    }
    let mut command = std::process::Command::new("git");
    command
        .current_dir(repository)
        .args(["ls-files", "--cached", "-z"]);
    for (name, _) in std::env::vars_os() {
        if name.to_str().is_some_and(|name| name.starts_with("GIT_")) {
            command.env_remove(name);
        }
    }
    let output = command.output().map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(format!(
            "cannot read tracked Rust inventory: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    if !output.stdout.is_empty() && !output.stdout.ends_with(&[0]) {
        return Err("incomplete tracked source inventory".into());
    }
    for raw in output
        .stdout
        .split(|byte| *byte == 0)
        .filter(|path| !path.is_empty())
    {
        let relative = std::str::from_utf8(raw).map_err(|error| error.to_string())?;
        if relative.contains(['\\', ':', '\0'])
            || relative
                .split('/')
                .any(|part| matches!(part, "" | "." | ".."))
        {
            return Err(format!("invalid tracked source path: {relative}"));
        }
        if is_rust_source(Path::new(relative)) {
            files.push(repository.join(relative));
        }
    }
    Ok(())
}

fn relative_rust_source(repository: &Path, path: &Path) -> Result<String, String> {
    path.strip_prefix(repository)
        .map_err(|error| error.to_string())?
        .components()
        .map(|component| {
            component
                .as_os_str()
                .to_str()
                .ok_or("non-UTF8 Rust source path")
        })
        .collect::<Result<Vec<_>, _>>()
        .map(|parts| parts.join("/"))
        .map_err(str::to_owned)
}

fn repository_rust_digests(
    repository: &Path,
    mut files: Vec<std::path::PathBuf>,
) -> Result<BTreeMap<String, String>, String> {
    source_files(repository, &mut files, true)?;
    include_tracked_rust_inputs(repository, &mut files)?;
    files.sort();
    files.dedup();
    files
        .into_iter()
        .map(|path| {
            let relative = relative_rust_source(repository, &path)?;
            let digest = digest_source(repository, &relative)?;
            Ok((relative, digest))
        })
        .collect()
}

fn include_registered_rust_inputs(
    repository: &Path,
    proof: &ProofBaseline,
    registrations: &BTreeMap<String, Registration>,
    files: &mut Vec<std::path::PathBuf>,
) -> Result<(), String> {
    for registration in registrations.values() {
        for relative in &registration.inputs {
            if proof.roots.contains_key(relative) || !is_rust_source(Path::new(relative)) {
                continue;
            }
            if relative.contains(['\\', ':', '\0'])
                || relative
                    .split('/')
                    .any(|part| matches!(part, "" | "." | ".."))
            {
                return Err(format!("invalid registered alias source path: {relative}"));
            }
            let path = repository.join(relative);
            let metadata =
                fs::symlink_metadata(&path).map_err(|error| format!("{relative}: {error}"))?;
            if !metadata.is_file()
                || path
                    .canonicalize()
                    .map_err(|error| format!("{relative}: {error}"))?
                    != path
            {
                return Err(format!(
                    "nonregular or aliased registered alias source: {relative}"
                ));
            }
            files.push(path);
        }
    }
    files.sort();
    files.dedup();
    Ok(())
}

pub(super) struct SourceCensus {
    pub(super) discovered: BTreeMap<String, BTreeMap<String, String>>,
    pub(super) digests: BTreeMap<String, String>,
}

pub(super) fn census(
    repository: &Path,
    proof: &ProofBaseline,
    registrations: &BTreeMap<String, Registration>,
) -> Result<SourceCensus, String> {
    let mut rule_names = BTreeMap::new();
    let mut owners: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut aliases = AliasEdges::new();
    for (root, binding) in &proof.roots {
        for rule in binding.shared_rules.keys() {
            if !rule_names.contains_key(rule) {
                let source = fs::read_to_string(repository.join(rule))
                    .map_err(|error| format!("{rule}: {error}"))?;
                syn::parse_file(&source).map_err(|error| format!("{rule}: {error}"))?;
                let stream = source
                    .parse::<TokenStream>()
                    .map_err(|error| format!("{rule}: {error}"))?;
                let mut names = BTreeSet::new();
                visit_aliases(stream, &mut aliases, &mut names);
                rule_names.insert(rule.clone(), names);
            }
            for name in &rule_names[rule] {
                owners.entry(name.clone()).or_default().insert(root.clone());
            }
        }
    }
    let mut files = Vec::new();
    for entry in super::super::entries(&repository.join("crates"))? {
        let krate = entry.path();
        if !super::super::directory(&krate)? {
            return Err(format!("missing crate directory: {}", krate.display()));
        }
        let source = krate.join("src");
        if super::super::directory(&source)? {
            source_files(&source, &mut files, false)?;
        }
        let build = krate.join("build.rs");
        match fs::symlink_metadata(&build) {
            Ok(meta) if meta.is_file() => files.push(build),
            Ok(_) => return Err(format!("nonregular build source: {}", build.display())),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("{}: {error}", build.display())),
        }
    }
    let ci = repository.join("tests/ci");
    if super::super::directory(&ci)? {
        source_files(&ci, &mut files, false)?;
    }
    include_registered_rust_inputs(repository, proof, registrations, &mut files)?;
    let digests = repository_rust_digests(repository, files.clone())?;
    let mut sources = Vec::new();
    for path in files {
        let relative = relative_rust_source(repository, &path)?;
        if relative.contains(['\\', ':', '\0'])
            || relative
                .split('/')
                .any(|part| matches!(part, "" | "." | ".."))
            || !fs::symlink_metadata(&path)
                .map_err(|error| error.to_string())?
                .is_file()
            || path.canonicalize().map_err(|error| error.to_string())? != path
        {
            return Err(format!("nonregular or aliased Rust source: {relative}"));
        }
        let bytes = fs::read(&path).map_err(|error| format!("{relative}: {error}"))?;
        let source = std::str::from_utf8(&bytes).map_err(|error| format!("{relative}: {error}"))?;
        let stream = source
            .parse::<TokenStream>()
            .map_err(|error| format!("{relative}: {error}"))?;
        let mut names = BTreeSet::new();
        visit_names(stream.clone(), &mut names);
        visit_aliases(stream, &mut aliases, &mut BTreeSet::new());
        sources.push(SourceMention {
            relative,
            digest: format!("sha256:{:x}", Sha256::digest(&bytes)),
            names,
        });
    }
    expand_alias_owners(&mut owners, &aliases);
    let mut discovered: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for source in sources {
        if digests.get(&source.relative) != Some(&source.digest) {
            return Err(format!(
                "inconsistent Rust source during lexical census: {}",
                source.relative
            ));
        }
        let mut impacted = BTreeSet::new();
        for name in &source.names {
            if let Some(roots) = owners.get(name) {
                impacted.extend(roots.iter());
            }
        }
        for root in impacted {
            if !registrations[root].inputs.contains(&source.relative) {
                discovered
                    .entry(root.clone())
                    .or_default()
                    .insert(source.relative.clone(), source.digest.clone());
            }
        }
    }
    Ok(SourceCensus {
        discovered,
        digests,
    })
}

#[cfg(test)]
fn discover(
    repository: &Path,
    proof: &ProofBaseline,
    registrations: &BTreeMap<String, Registration>,
) -> Result<BTreeMap<String, BTreeMap<String, String>>, String> {
    Ok(census(repository, proof, registrations)?.discovered)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_binding(shared: &[&str]) -> (String, ProofBaseline, BTreeMap<String, Registration>) {
        let root = "crates/fixture/tests/formal/check.rs".to_owned();
        let proof = ProofBaseline {
            roots: BTreeMap::from([(
                root.clone(),
                RootBinding {
                    digest: String::new(),
                    objects: BTreeMap::new(),
                    shared_rules: shared
                        .iter()
                        .map(|path| ((*path).to_owned(), String::new()))
                        .collect(),
                },
            )]),
        };
        let registrations = BTreeMap::from([(
            root.clone(),
            Registration {
                key: "fixture".into(),
                root: root.clone(),
                positive: "check::positive".into(),
                negative: "check::negative".into(),
                assertion: "assert(false)".into(),
                inputs: shared.iter().map(|path| (*path).to_owned()).collect(),
                phases: Vec::new(),
            },
        )]);
        (root, proof, registrations)
    }

    #[test]
    fn registered_shared_input_alias_outside_producer_scan_remains_bound() {
        let temporary = tempfile::tempdir().expect("temporary census");
        let repository = temporary.path().canonicalize().expect("canonical census");
        let shared = "crates/fixture/tests/support/helper.rs";
        let shared_path = repository.join(shared);
        fs::create_dir_all(shared_path.parent().expect("shared directory"))
            .expect("create shared directory");
        fs::write(shared_path, "macro_rules! external_guard { () => { true } } pub use external_guard as external_alias;").expect("shared source");
        let consumer = "crates/fixture/src/consumer.rs";
        let consumer_path = repository.join(consumer);
        fs::create_dir_all(consumer_path.parent().expect("consumer directory"))
            .expect("create consumer directory");
        fs::write(consumer_path, "fn consumer() { external_alias!(); }").expect("consumer source");
        let (root, proof, registrations) = fixture_binding(&[shared]);
        let discovered = discover(&repository, &proof, &registrations).expect("census");
        assert!(
            discovered
                .get(&root)
                .is_some_and(|sources| sources.contains_key(consumer)),
            "consumer of registered shared alias must be discovered"
        );
    }

    #[test]
    fn explicitly_registered_producer_alias_outside_scan_remains_bound_and_bad_paths_refuse() {
        let temporary = tempfile::tempdir().expect("temporary census");
        let repository = temporary.path().canonicalize().expect("canonical census");
        let source = repository.join("crates/fixture/src");
        fs::create_dir_all(&source).expect("source directory");
        let shared = "crates/fixture/src/rule.rs";
        fs::write(
            repository.join(shared),
            "macro_rules! accept { () => { true } }",
        )
        .expect("shared rule");
        let outside = "crates/fixture/tests/support/reexport.rs";
        let outside_path = repository.join(outside);
        fs::create_dir_all(outside_path.parent().expect("registered input directory"))
            .expect("outside directory");
        fs::write(
            &outside_path,
            "pub use crate::rule::accept as explicit_alias;",
        )
        .expect("registered alias");
        let consumer = "crates/fixture/src/consumer.rs";
        fs::write(
            repository.join(consumer),
            "fn consumer() { explicit_alias!(); }",
        )
        .expect("consumer source");
        let (root, proof, mut registrations) = fixture_binding(&[shared]);
        registrations
            .get_mut(&root)
            .expect("registration")
            .inputs
            .push(outside.into());
        let discovered = discover(&repository, &proof, &registrations).expect("census");
        assert!(
            discovered
                .get(&root)
                .is_some_and(|sources| sources.contains_key(consumer)),
            "registered producer alias must reach its consumer"
        );
        registrations
            .get_mut(&root)
            .expect("registration")
            .inputs
            .push("../escape.rs".into());
        assert!(
            discover(&repository, &proof, &registrations)
                .unwrap_err()
                .contains("invalid registered alias source path")
        );
        registrations
            .get_mut(&root)
            .expect("registration")
            .inputs
            .pop();
        #[cfg(unix)]
        {
            let symlink = "crates/fixture/tests/support/linked.rs";
            std::os::unix::fs::symlink(&outside_path, repository.join(symlink))
                .expect("fixture symlink");
            registrations
                .get_mut(&root)
                .expect("registration")
                .inputs
                .push(symlink.into());
            assert!(
                discover(&repository, &proof, &registrations)
                    .unwrap_err()
                    .contains("nonregular or aliased registered alias source")
            );
        }
    }

    #[test]
    fn alias_owners_merge_monotonically_and_cycles_terminate() {
        let mut owners = BTreeMap::from([
            ("accept".to_owned(), BTreeSet::from(["root-a".to_owned()])),
            ("another".to_owned(), BTreeSet::from(["root-b".to_owned()])),
        ]);
        let aliases = BTreeMap::from([
            ("accept".to_owned(), BTreeSet::from(["shared".to_owned()])),
            ("another".to_owned(), BTreeSet::from(["shared".to_owned()])),
            (
                "shared".to_owned(),
                BTreeSet::from(["accept".to_owned(), "ultimate".to_owned()]),
            ),
            (
                "unrelated".to_owned(),
                BTreeSet::from(["not_owned".to_owned()]),
            ),
        ]);
        expand_alias_owners(&mut owners, &aliases);
        let both = BTreeSet::from(["root-a".to_owned(), "root-b".to_owned()]);
        assert_eq!(owners["shared"], both);
        assert_eq!(owners["ultimate"], both);
        assert_eq!(owners["accept"], both);
        assert!(!owners.contains_key("not_owned"));
    }

    #[test]
    fn discovers_cross_file_macro_alias_chains_and_nested_definitions_without_unrelated_mentions() {
        let temporary = tempfile::tempdir().expect("temporary census");
        let repository = temporary.path().canonicalize().expect("canonical census");
        let source = repository.join("crates/fixture/src");
        fs::create_dir_all(&source).expect("fixture source directory");
        let write = |name: &str, bytes: &str| {
            fs::write(source.join(name), bytes).expect("fixture source");
        };
        write(
            "rule.rs",
            "macro_rules! accept { () => { true } } mod nested { macro_rules! inner_guard { () => { true } } }",
        );
        write("z_reexport.rs", "pub use crate::rule::accept as renamed;");
        write(
            "y_chain.rs",
            "pub use crate::reexports::{nested::{renamed as twice_renamed}};",
        );
        write("a_consumer.rs", "fn consumer() { twice_renamed!(); }");
        write(
            "wrapper.rs",
            "macro_rules! wrapper { () => {{ twice_renamed!() }} }",
        );
        write("wrapped_consumer.rs", "fn consumer() { wrapper!(); }");
        write(
            "nested_rule_consumer.rs",
            "fn consumer() { inner_guard!(); }",
        );
        write(
            "unrelated.rs",
            "pub use crate::elsewhere::other as unrelated; fn consumer() { unrelated!(); let _ = \"accept renamed inner_guard\"; }",
        );
        write("cast_only.rs", "fn consumer(x: u32) { let _ = x as u64; }");
        write(
            "cast_source.rs",
            "fn consumer() { let accept = 1u32; let _ = accept as u64; }",
        );
        let (root, proof, registrations) = fixture_binding(&["crates/fixture/src/rule.rs"]);
        let discovered = discover(&repository, &proof, &registrations).expect("census");
        let actual = &discovered[&root];
        for file in [
            "z_reexport.rs",
            "y_chain.rs",
            "a_consumer.rs",
            "wrapper.rs",
            "wrapped_consumer.rs",
            "nested_rule_consumer.rs",
            "cast_source.rs",
        ] {
            assert!(
                actual.contains_key(&format!("crates/fixture/src/{file}")),
                "missing {file}"
            );
        }
        assert!(!actual.contains_key("crates/fixture/src/unrelated.rs"));
        assert!(!actual.contains_key("crates/fixture/src/cast_only.rs"));
        assert_eq!(actual.len(), 7);
        let consumer = "crates/fixture/src/a_consumer.rs";
        let original_digest = actual[consumer].clone();
        write("a_consumer.rs", "fn consumer() { twice_renamed!(false); }");
        let changed = discover(&repository, &proof, &registrations).expect("changed census");
        assert_ne!(changed[&root][consumer], original_digest);
    }
}
