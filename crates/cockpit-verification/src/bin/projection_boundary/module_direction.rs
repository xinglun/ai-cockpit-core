use proc_macro2::{TokenStream, TokenTree};
use std::{collections::BTreeSet, fs, path::Path};
use syn::{ItemMod, ItemUse, UseTree, visit::Visit};

#[path = "reviewed_module_sources.rs"]
mod reviewed_module_sources;

#[path = "scope_matcher_binding.rs"]
mod scope_matcher_binding;

#[path = "exact_review_close_binding.rs"]
mod exact_review_close_binding;

#[path = "candidate_version_binding.rs"]
mod candidate_version_binding;

#[path = "object_selector_binding.rs"]
mod object_selector_binding;

#[path = "intake_dependency_binding.rs"]
mod intake_dependency_binding;

#[path = "runtime_observation_binding.rs"]
mod runtime_observation_binding;

#[path = "business_rule_source_binding.rs"]
mod business_rule_source_binding;

pub(super) fn reviewed_macro_drift(repo: &std::path::Path) -> Result<serde_json::Value, String> {
    reviewed_module_sources::reviewed_macro_drift(repo)
}

const REPORT: &[&str] = &["repository_gate_report"];
const SELECTION: &[&str] = &["workspace_package_runner", "package_selection"];
const ISOLATION_CHECKOUT: &[&str] = &["isolation_checkout"];
const CANDIDATE_VERSION_ADAPTER: &[&str] = &["candidate_version"];
const RELEASE_WORKTREE_OWNERSHIP: &[&str] = &["release_worktree_ownership"];
const CANDIDATE_REGISTRATION: &[&str] = &["repository_gate_inventory", "candidate", "registration"];
const CANDIDATE_ASSESSMENT: &[&str] = &["repository_gate_inventory", "candidate", "assessment"];
const TARGET_PLAN: &[&str] = &["workspace_package_runner", "target_plan"];
const EXTERNAL: &[&str] = &[
    "anyhow",
    "core",
    "hex",
    "serde",
    "serde_json",
    "sha2",
    "std",
    "tempfile",
];

const COORDINATION_STORAGE: &[&str] = &["coordination_store"];
const COLLABORATION_APPLICATION: &[&str] = &["collaboration"];
const CLOSEOUT_RULES: &[&str] = &["closeout_rules"];
const CLOSEOUT_USE_CASE: &[&str] = &["closeout_use_case"];
const CLOSEOUT_STORAGE: &[&str] = &["closeout_storage"];

const PURE_BUSINESS: &[&str] = &["production pure business"];
const PURE_BUSINESS_CRATES: &[&str] = &[
    "cockpit-core",
    "cockpit-protocol",
    "cockpit-evidence",
    "cockpit-knowledge",
];

fn pure_path_observes_files(name: &str) -> bool {
    matches!(
        name,
        "canonicalize"
            | "exists"
            | "try_exists"
            | "is_file"
            | "is_dir"
            | "is_symlink"
            | "metadata"
            | "symlink_metadata"
            | "read_dir"
            | "read_link"
    )
}

fn pure_effect_macro(name: &str) -> bool {
    matches!(
        name,
        "include"
            | "include_str"
            | "include_bytes"
            | "env"
            | "option_env"
            | "print"
            | "println"
            | "eprint"
            | "eprintln"
            | "dbg"
            | "asm"
            | "global_asm"
    )
}

fn pure_effect_path(path: &[String]) -> bool {
    let mut parts = path.iter().map(String::as_str);
    (match parts.next() {
        Some("std") => match parts.next() {
            Some("collections" | "fmt" | "num" | "str" | "string" | "vec") => false,
            Some("convert") => !parts.eq(["identity"]),
            Some("slice") => !parts.eq(["from_ref"]),
            Some("path") => !matches!(
                parts.next(),
                Some(
                    "Path" | "PathBuf" | "Component" | "Components" | "Prefix" | "PrefixComponent"
                )
            ),
            _ => true,
        },
        Some("cap_std" | "cap_fs_ext" | "cap_primitives" | "libc" | "windows_sys") => true,
        _ => false,
    }) || path.last().is_some_and(|name| {
        path.iter()
            .any(|part| matches!(part.as_str(), "Path" | "PathBuf"))
            && pure_path_observes_files(name)
    })
}

const GOVERNANCE_DOMAIN: &[&str] = &["governance", "domain"];
const GOVERNANCE_APPLICATION: &[&str] = &["governance", "application"];
const GOVERNANCE_RUNTIME: &[&str] = &["governance", "runtime"];
const GOVERNANCE_RUNTIME_TEST: &[&str] = &["governance", "runtime_test"];

const DOCUMENT_READER: &[&str] = &["documentation_reader", "scoped_read"];
const DOCUMENT_READER_SOURCE: &str =
    "crates/cockpit-verification/src/documentation_reader/scoped_read.rs";

const BUDGET_PRESENCE: &[&str] = &["documentation_budget", "scoped_presence"];
const BUDGET_PRESENCE_SOURCE: &str =
    "crates/cockpit-verification/src/documentation_budget/scoped_presence.rs";

fn scoped_read_boundary(boundary: &[&str]) -> bool {
    matches!(boundary, DOCUMENT_READER | BUDGET_PRESENCE)
}

fn scoped_read_test_only(attributes: &[syn::Attribute]) -> bool {
    attributes.iter().any(|attribute| {
        attribute.path().is_ident("cfg")
            && attribute
                .parse_args::<syn::Ident>()
                .is_ok_and(|predicate| predicate == "test")
    })
}

fn document_reader_path_allowed(path: &[String]) -> bool {
    let mut parts = path.iter().map(String::as_str);
    matches!(
        (parts.next(), parts.next(), parts.next(), parts.next()),
        (
            Some("cap_std"),
            Some("fs"),
            Some("Dir" | "OpenOptions"),
            None
        ) | (Some("cap_fs_ext"), Some("OpenOptionsExt"), None, None)
            | (Some("libc"), Some("O_NONBLOCK"), None, None)
            | (Some("std"), Some("io"), None | Some("Read"), None)
            | (Some("std"), Some("path"), Some("Component" | "Path"), None)
            | (Some("io"), Some("Result"), None, None)
            | (Some("Component"), Some("Normal"), None, None)
            | (Some("OpenOptions" | "String"), Some("new"), None, None)
            | (Some("io"), Some("Error"), Some("new"), None)
            | (Some("io"), Some("ErrorKind"), Some("InvalidInput"), None)
    )
}

fn budget_presence_path_allowed(path: &[String]) -> bool {
    let mut parts = path.iter().map(String::as_str);
    matches!(
        (parts.next(), parts.next(), parts.next(), parts.next()),
        (
            Some("cap_std"),
            Some("fs"),
            Some("Dir" | "Metadata" | "MetadataExt"),
            None
        ) | (Some("std"), Some("ffi"), Some("OsStr"), None)
            | (Some("std"), Some("io"), None, None)
            | (
                Some("std"),
                Some("path"),
                Some("Component" | "Path" | "PathBuf"),
                None
            )
            | (Some("io"), Some("Error" | "Result"), None, None)
            | (Some("io"), Some("Error"), Some("new" | "other"), None)
            | (
                Some("io"),
                Some("ErrorKind"),
                Some("InvalidInput" | "NotFound"),
                None
            )
            | (Some("Component"), Some("Normal"), None, None)
            | (Some("PathBuf"), Some("new"), None, None)
            | (
                Some("Presence"),
                Some("Present" | "ConfirmedAbsent" | "Unresolved"),
                None,
                None
            )
    )
}

fn budget_presence_method_allowed(method: &str) -> bool {
    matches!(
        method,
        "and_then"
            | "any"
            | "as_os_str"
            | "as_ref"
            | "components"
            | "dev"
            | "dir_metadata"
            | "entries"
            | "file_name"
            | "file_type"
            | "ino"
            | "is_empty"
            | "is_file"
            | "is_none"
            | "is_symlink"
            | "kind"
            | "metadata"
            | "next"
            | "ok_or_else"
            | "open_dir"
            | "peek"
            | "peekable"
            | "push"
            | "symlink_metadata"
            | "unwrap_or"
    )
}

fn hardened_boundary(boundary: &[&str]) -> bool {
    matches!(
        boundary,
        COORDINATION_STORAGE
            | COLLABORATION_APPLICATION
            | CLOSEOUT_RULES
            | CLOSEOUT_USE_CASE
            | CLOSEOUT_STORAGE
            | GOVERNANCE_DOMAIN
            | GOVERNANCE_APPLICATION
            | GOVERNANCE_RUNTIME
            | GOVERNANCE_RUNTIME_TEST
    )
}

fn forbidden_hardened_path(boundary: &[&str], path: &[String]) -> bool {
    let has = |part: &str| path.iter().any(|segment| segment == part);
    let starts = |prefix: &[&str]| {
        path.iter()
            .map(String::as_str)
            .zip(prefix.iter().copied())
            .all(|(part, expected)| part == expected)
            && path.len() >= prefix.len()
    };
    let concrete_effect = starts(&["std", "process"]) || starts(&["std", "net"]);
    let concrete_storage = starts(&["std", "fs"]);
    let host_adapter = has("hosted_review_api") || has("gitlab_observation");
    let outer_service = has("cockpit_repository") || has("cockpit_cli") || has("cockpit_mcp");
    let parent_glob = starts(&["crate", "*"]);
    match boundary {
        COORDINATION_STORAGE => {
            parent_glob
                || has("collaboration")
                || has("refresh_and_admit_collaboration_action")
                || has("admit_collaboration_action")
                || has("run_admitted_composition")
                || has("ResourceClaimMode")
                || has("ResourceConflict")
        }
        CLOSEOUT_RULES | CLOSEOUT_USE_CASE => {
            concrete_effect || concrete_storage || host_adapter || outer_service || parent_glob
        }
        CLOSEOUT_STORAGE => concrete_effect || host_adapter || has("cockpit_agent"),
        GOVERNANCE_RUNTIME => outer_service || host_adapter || parent_glob || concrete_effect,
        GOVERNANCE_RUNTIME_TEST => outer_service || host_adapter,
        GOVERNANCE_DOMAIN | GOVERNANCE_APPLICATION => {
            let root = path.first().map(String::as_str);
            let next = path.get(1).map(String::as_str);
            match root {
                Some("std" | "core") => !matches!(next, Some("collections" | "str" | "num")),
                Some("crate") => !matches!(next, Some("Digest" | "governance")),
                Some("cockpit_core") if boundary == GOVERNANCE_APPLICATION => !matches!(
                    next,
                    Some("Digest" | "governance" | "is_canonical_work_item_id")
                ),
                Some(name) if name.starts_with("cockpit_") => true,
                Some("cap_std" | "libc" | "rustix" | "git2" | "gix" | "tokio" | "reqwest") => true,
                _ => false,
            }
        }
        _ => false,
    }
}

const HARDENED_MODULES: [(&str, &str, &[&str]); 5] = [
    (
        "cockpit-repository",
        "collaboration",
        COLLABORATION_APPLICATION,
    ),
    (
        "cockpit-repository",
        "coordination_store",
        COORDINATION_STORAGE,
    ),
    ("cockpit-protocol", "superseded_review", CLOSEOUT_RULES),
    ("cockpit-agent", "superseded_review", CLOSEOUT_USE_CASE),
    ("cockpit-repository", "superseded_review", CLOSEOUT_STORAGE),
];

fn validate_hardened(repo: &Path) -> Result<(), String> {
    for (krate, module, boundary) in HARDENED_MODULES {
        let root = repo.join("crates").join(krate).join("src");
        let scope = [module];
        check_file(
            &root.join(format!("{module}.rs")),
            boundary,
            &scope,
            Some(repo),
        )?;
        let children = root.join(module);
        match fs::symlink_metadata(&children) {
            Ok(meta) if meta.is_dir() => check_directory(&children, boundary, &scope, Some(repo))?,
            Ok(_) => {
                return Err(format!(
                    "{}: expected a module directory",
                    children.display()
                ));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("{}: {error}", children.display())),
        }
    }
    Ok(())
}

fn check_scoped_read_attachment(source: &str, module: &str, cfg: &str) -> Result<(), String> {
    let declarations = module_declarations(source)?;
    let mut modules = declarations.iter().filter(|item| item.ident == module);
    let expected = cfg
        .parse::<TokenStream>()
        .map_err(|error| error.to_string())?
        .to_string();
    if modules.next().is_some_and(|item| {
        item.content.is_none()
            && matches!(item.attrs.as_slice(), [attribute]
                if attribute.path().is_ident("cfg")
                    && attribute.meta.require_list().is_ok_and(|list| list.tokens.to_string() == expected))
    }) && modules.next().is_none()
    {
        Ok(())
    } else if module == DOCUMENT_READER[1] {
        Err("documentation reader must keep its local scoped reader declaration".into())
    } else {
        Err(format!("expected a single local {module} declaration with cfg({cfg})"))
    }
}

fn validate_scoped_read(
    repo: &Path,
    owner: &str,
    leaf: &str,
    boundary: &[&str],
    cfg: &str,
) -> Result<(), String> {
    reviewed_module_sources::require_regular_module(repo, owner)?;
    let owner = repo.join(owner);
    let source =
        fs::read_to_string(&owner).map_err(|error| format!("{}: {error}", owner.display()))?;
    check_scoped_read_attachment(&source, boundary[1], cfg)?;
    check_file(&repo.join(leaf), boundary, boundary, Some(repo))
}

pub(super) fn validate(repo: &Path) -> Result<(), String> {
    scope_matcher_binding::validate(repo)?;
    exact_review_close_binding::validate(repo)?;
    candidate_version_binding::validate(repo)?;
    object_selector_binding::validate(repo)?;
    intake_dependency_binding::validate(repo)?;
    runtime_observation_binding::validate(repo)?;
    validate_scoped_read(
        repo,
        "crates/cockpit-verification/src/documentation_reader.rs",
        DOCUMENT_READER_SOURCE,
        DOCUMENT_READER,
        "any(unix, all(windows, test))",
    )?;
    validate_scoped_read(
        repo,
        "crates/cockpit-verification/src/documentation_budget.rs",
        BUDGET_PRESENCE_SOURCE,
        BUDGET_PRESENCE,
        "unix",
    )?;
    business_rule_source_binding::validate(repo)?;
    for boundary in [
        REPORT,
        SELECTION,
        TARGET_PLAN,
        ISOLATION_CHECKOUT,
        CANDIDATE_VERSION_ADAPTER,
        CANDIDATE_REGISTRATION,
        CANDIDATE_ASSESSMENT,
    ] {
        let root = repo.join("crates/cockpit-cli/src");
        let name = boundary.join("/");
        check_file(&root.join(format!("{name}.rs")), boundary, boundary, None)?;
        let children = root.join(&name);
        match fs::symlink_metadata(&children) {
            Ok(metadata) if metadata.is_dir() => {
                check_directory(&children, boundary, boundary, None)?
            }
            Ok(_) => {
                return Err(format!(
                    "{}: expected a module directory",
                    children.display()
                ));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("{}: {error}", children.display())),
        }
    }
    check_directory(
        &repo.join("crates/cockpit-release/src"),
        RELEASE_WORKTREE_OWNERSHIP,
        &[],
        Some(repo),
    )?;
    for krate in PURE_BUSINESS_CRATES {
        check_directory(
            &repo.join("crates").join(krate).join("src"),
            PURE_BUSINESS,
            &[],
            Some(repo),
        )?;
    }
    validate_hardened(repo)?;
    validate_governance(repo)
}

const GOVERNANCE_OWNERS: &[(&str, &[&str], &[&str])] = &[
    (
        "cockpit-core",
        GOVERNANCE_DOMAIN,
        &[
            "git_effect_authority",
            "governance_assurance",
            "governance_rule_change",
            "project_rule_draft",
        ],
    ),
    (
        "cockpit-repository",
        GOVERNANCE_APPLICATION,
        &[
            "audit",
            "managed_git_effect",
            "project_rule_draft",
            "rule_publication",
        ],
    ),
];

fn module_declarations(source: &str) -> Result<Vec<ItemMod>, String> {
    Ok(syn::parse_file(source)
        .map_err(|error| format!("parse Rust module: {error}"))?
        .items
        .into_iter()
        .filter_map(|item| match item {
            syn::Item::Mod(module) => Some(module),
            _ => None,
        })
        .collect())
}

fn require_local_governance_module(parent: &[ItemMod], name: &str) -> Result<(), String> {
    let check = |module: &&ItemMod| module.ident == name;
    let mut found = parent.iter().filter(check);
    if found
        .next()
        .is_some_and(|module| module.content.is_none() && module.attrs.is_empty())
        && found.next().is_none()
    {
        Ok(())
    } else {
        Err(format!(
            "{name} must be declared once as an unconditional local governance module"
        ))
    }
}

fn reject_duplicate_governance_owner(
    root: &Path,
    declared: &[ItemMod],
    name: &str,
) -> Result<(), String> {
    if declared.iter().any(|module| module.ident == name) {
        return Err(format!(
            "{}: {name} must not be declared outside its governance owner",
            root.display()
        ));
    }
    for leaf in [name.to_owned(), format!("{name}.rs")] {
        match fs::symlink_metadata(root.join(&leaf)) {
            Ok(_) => {
                return Err(format!(
                    "{}/{leaf}: duplicate governance source; keep only the canonical owner",
                    root.display()
                ));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("{}/{leaf}: {error}", root.display())),
        }
    }
    Ok(())
}

fn validate_governance(repo: &Path) -> Result<(), String> {
    let read = |path: &Path| {
        fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))
    };
    for &(krate, boundary, names) in GOVERNANCE_OWNERS {
        let root = repo.join("crates").join(krate).join("src");
        let root_modules = module_declarations(&read(&root.join("lib.rs"))?)?;
        require_local_governance_module(&root_modules, "governance")?;
        let context = root.join("governance.rs");
        let declared = module_declarations(&read(&context)?)?;
        for name in names {
            require_local_governance_module(&declared, name)?;
            reject_duplicate_governance_owner(&root, &root_modules, name)?;
        }
        check_file(&context, boundary, &["governance"], Some(repo))?;
        check_directory(
            &root.join("governance"),
            boundary,
            &["governance"],
            Some(repo),
        )?;
    }
    let root = repo.join("crates/cockpit-protocol/src");
    reject_duplicate_governance_owner(
        &root,
        &module_declarations(&read(&root.join("lib.rs"))?)?,
        "governance_rule_change",
    )
}

fn check_directory(
    path: &Path,
    boundary: &[&str],
    module: &[&str],
    repo: Option<&Path>,
) -> Result<(), String> {
    let entries = fs::read_dir(path)
        .map_err(|error| format!("{}: {error}", path.display()))?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<std::io::Result<BTreeSet<_>>>()
        .map_err(|error| format!("{}: {error}", path.display()))?;
    for entry in entries {
        let meta = fs::symlink_metadata(&entry)
            .map_err(|error| format!("{}: {error}", entry.display()))?;
        if repo.is_some() && meta.is_symlink() {
            return Err(format!(
                "{}: linked source is outside the permitted module boundary",
                entry.display()
            ));
        }
        if meta.is_dir() {
            let name = entry
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(|| format!("invalid module directory {}", entry.display()))?;
            let scope = [module, &[name]].concat();
            let boundary = if boundary == GOVERNANCE_APPLICATION
                && scope.as_slice() == ["governance", "runtime"]
            {
                GOVERNANCE_RUNTIME
            } else {
                boundary
            };
            check_directory(&entry, boundary, &scope, repo)?;
        } else if entry.extension().is_some_and(|extension| extension == "rs") {
            let name = entry
                .file_stem()
                .and_then(|name| name.to_str())
                .ok_or_else(|| format!("invalid module file {}", entry.display()))?;
            let mut scope = module.to_vec();
            if name != "mod" {
                scope.push(name);
            }
            let boundary = if boundary == GOVERNANCE_APPLICATION
                && scope.as_slice() == ["governance", "runtime"]
            {
                GOVERNANCE_RUNTIME
            } else {
                boundary
            };
            check_file(&entry, boundary, &scope, repo)?;
        }
    }
    Ok(())
}

fn require_runtime_test_attachment(source: &str) -> Result<(), String> {
    let owners = module_declarations(source)?;
    let declared = owners
        .iter()
        .filter(|module| module.ident == "capacity_native_tests")
        .collect::<Vec<_>>();
    if matches!(declared.as_slice(), [module]
        if module.content.is_none()
            && matches!(module.attrs.as_slice(), [attr]
                if attr.path().is_ident("cfg") && attr.parse_args::<syn::Ident>().is_ok_and(|name| name == "test")))
    {
        Ok(())
    } else {
        Err(
            "governance runtime capacity fixture must remain a single local #[cfg(test)] module"
                .into(),
        )
    }
}

fn check_file(
    path: &Path,
    boundary: &[&str],
    module: &[&str],
    repo: Option<&Path>,
) -> Result<(), String> {
    let relative = repo
        .map(|repo| reviewed_module_sources::relative_path(repo, path))
        .transpose()?;
    if let (Some(repo), Some(relative)) = (repo, relative.as_deref()) {
        reviewed_module_sources::require_regular_module(repo, relative)?;
    } else {
        let metadata =
            fs::symlink_metadata(path).map_err(|error| format!("{}: {error}", path.display()))?;
        if !metadata.is_file() {
            return Err(format!(
                "{}: expected a regular Rust module",
                path.display()
            ));
        }
    }
    let source =
        fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let boundary = if boundary == GOVERNANCE_RUNTIME
        && relative.as_deref()
            == Some(
                "crates/cockpit-repository/src/governance/runtime/qualified_local/capacity_native_tests.rs",
            ) {
        let parent = path
            .parent()
            .and_then(Path::parent)
            .ok_or("missing runtime test owner")?
            .join("qualified_local.rs");
        let declaration = fs::read_to_string(&parent)
            .map_err(|error| format!("{}: {error}", parent.display()))?;
        require_runtime_test_attachment(&declaration)?;
        GOVERNANCE_RUNTIME_TEST
    } else {
        boundary
    };
    let referenced = check_source_at(&source, boundary, module, relative.as_deref())
        .map_err(|error| format!("{}: {error}", path.display()))?;
    for (file, name) in referenced {
        let repo = repo.ok_or("explicit module source lacks repository custody")?;
        check_file(
            &repo.join(file),
            boundary,
            &[module, &[name]].concat(),
            Some(repo),
        )?;
    }
    Ok(())
}

#[cfg(test)]
fn check_source(source: &str, boundary: &[&str], module: &[&str]) -> Result<(), String> {
    check_source_at(source, boundary, module, None).map(|_| ())
}

fn check_source_at(
    source: &str,
    boundary: &[&str],
    module: &[&str],
    relative: Option<&str>,
) -> Result<Vec<(&'static str, &'static str)>, String> {
    let ast = syn::parse_file(source).map_err(|error| format!("parse Rust module: {error}"))?;
    let mut check = Check {
        boundary,
        module: module.iter().map(|name| (*name).into()).collect(),
        violations: BTreeSet::new(),
        relative,
        file_module_depth: module.len(),
        referenced: Vec::new(),
        registered_macro_names: BTreeSet::new(),
    };
    check.visit_file(&ast);
    if check.violations.is_empty() {
        Ok(check.referenced)
    } else {
        Err(format!(
            "{} -> {}: dependency is outside the permitted module boundary",
            boundary.join("::"),
            check.violations.into_iter().collect::<Vec<_>>().join(", ")
        ))
    }
}

struct Check<'a> {
    boundary: &'a [&'a str],
    module: Vec<String>,
    violations: BTreeSet<String>,
    relative: Option<&'a str>,
    file_module_depth: usize,
    referenced: Vec<(&'static str, &'static str)>,
    registered_macro_names: BTreeSet<String>,
}

impl Check<'_> {
    fn path(&mut self, path: &[String], import: bool) {
        let Some(first) = path.first().map(String::as_str) else {
            return;
        };
        if self.boundary == PURE_BUSINESS {
            if pure_effect_path(path) {
                self.violations.insert(path.join("::"));
            }
            return;
        }
        if self.boundary == RELEASE_WORKTREE_OWNERSHIP {
            let std_effect =
                |name: &str| first == "std" && path.get(1).is_some_and(|part| part == name);
            let process = std_effect("process");
            let pid_only = path.iter().map(String::as_str).eq(["std", "process", "id"]);
            let module_is = |slice: &[&str]| {
                self.module
                    .iter()
                    .map(String::as_str)
                    .eq(slice.iter().copied())
            };
            let candidate_rule = self
                .module
                .get(1)
                .is_some_and(|module| module == "candidate_policy");
            let exact_candidate_rule_import = import
                && self.relative == Some(candidate_version_binding::POLICY)
                && module_is(&["version_consistency", "candidate_policy"])
                && matches!(path, [parent, module, item]
                    if parent == "super"
                        && module == "candidate_version_rule"
                        && matches!(item.as_str(),
                            "candidate_manifest_version" | "candidate_lock_package_stale"
                            | "candidate_lock_fields" | "candidate_lock_nonempty_field"
                            | "candidate_lock_scan"));
            let candidate_parent_path = match first {
                "super" => {
                    matches!(path, [_, item] if matches!(item.as_str(), "invalid" | "is_plain_semantic_version"))
                        || exact_candidate_rule_import
                }
                "crate" => path
                    .iter()
                    .map(String::as_str)
                    .eq(["crate", "ReleaseError"]),
                _ => true,
            };
            if (path
                .iter()
                .any(|segment| segment == "candidate_version_rule")
                && !exact_candidate_rule_import)
                || (candidate_rule
                    && (!candidate_parent_path || process || std_effect("fs") || std_effect("net")))
                || (process && !pid_only && !module_is(&["version_consistency", "observation"]))
                || matches!(first, "cockpit_cli" | "cockpit_git" | "cockpit_isolation")
            {
                self.violations.insert(path.join("::"));
            }
            return;
        }
        if scoped_read_boundary(self.boundary) {
            let allowed = if self.boundary == DOCUMENT_READER {
                document_reader_path_allowed(path)
            } else {
                budget_presence_path_allowed(path)
            };
            if !allowed {
                self.violations.insert(path.join("::"));
            }
            return;
        }
        if hardened_boundary(self.boundary) {
            let upward = matches!(self.boundary, GOVERNANCE_DOMAIN | GOVERNANCE_APPLICATION)
                && path.iter().take_while(|part| *part == "super").count() >= self.module.len();
            if upward || forbidden_hardened_path(self.boundary, path) {
                self.violations.insert(path.join("::"));
            }
            return;
        }
        let candidate_data = matches!(self.boundary, CANDIDATE_REGISTRATION | CANDIDATE_ASSESSMENT);
        let second = path.get(1).map(String::as_str);
        if candidate_data
            && ((first == "std" && second == Some("process"))
                || (first == "cockpit_verification" && second != Some("gate_plan")))
        {
            self.violations.insert(path.join("::"));
            return;
        }
        if self.boundary == CANDIDATE_VERSION_ADAPTER && first == "cockpit_release" {
            let mut parts = path.iter().skip(1).map(String::as_str);
            let allowed = match (parts.next(), parts.next(), parts.next()) {
                (Some("ReleaseError"), None, None) => true,
                (
                    Some("version_consistency"),
                    Some(
                        "CandidateVersionReport"
                        | "CandidateVersionTag"
                        | "assess_candidate_version",
                    ),
                    None,
                ) => true,
                (Some("version_consistency"), Some("CandidateVersionTag"), Some("parse")) => {
                    parts.next().is_none()
                }
                _ => false,
            };
            if !allowed {
                self.violations.insert(path.join("::"));
            }
            return;
        }
        let allowed_external =
            EXTERNAL.contains(&first) || (candidate_data && first == "cockpit_verification");
        let resolved = match first {
            "crate" => path[1..].to_vec(),
            "self" => [&self.module[..], &path[1..]].concat(),
            "super" => {
                let levels = path.iter().take_while(|part| *part == "super").count();
                if levels > self.module.len() {
                    self.violations.insert(path.join("::"));
                    return;
                }
                [&self.module[..self.module.len() - levels], &path[levels..]].concat()
            }
            "local_repository_gates" | "workspace_package_runner" | "native_gate_execution" => {
                path.to_vec()
            }
            _ if import && !allowed_external => {
                self.violations.insert(path.join("::"));
                return;
            }
            _ => return,
        };
        let within_boundary = resolved
            .iter()
            .map(String::as_str)
            .take(self.boundary.len())
            .eq(self.boundary.iter().copied());
        let selection_helper = self.boundary == SELECTION
            && resolved.iter().map(String::as_str).eq([
                "workspace_package_runner",
                "target_plan",
                "workspace_member_root",
            ]);
        let assessment_input = self.boundary == CANDIDATE_ASSESSMENT
            && resolved.iter().map(String::as_str).eq([
                "repository_gate_inventory",
                "candidate",
                "registration",
                "PlannedGate",
            ]);
        if !within_boundary && !selection_helper && !assessment_input {
            self.violations.insert(path.join("::"));
        }
    }

    fn literal(&mut self, literal: &syn::LitStr) {
        if self.boundary == RELEASE_WORKTREE_OWNERSHIP {
            match literal.value().as_str() {
                "ls-files" => {
                    self.violations
                        .insert("Git checkout path enumeration".into());
                }
                "git" | "rev-parse"
                    if self
                        .module
                        .iter()
                        .map(String::as_str)
                        .eq(["version_consistency", "observation"]) =>
                {
                    self.violations
                        .insert("Git candidate observation belongs in the CLI adapter".into());
                }
                _ => {}
            }
        }
    }

    fn macro_paths(&mut self, tokens: TokenStream) {
        self.macro_paths_with_reviewed_self(tokens, None);
    }

    fn macro_paths_with_reviewed_self(&mut self, tokens: TokenStream, reviewed_self: Option<&str>) {
        let tokens: Vec<_> = tokens.into_iter().collect();
        for (index, token) in tokens.iter().enumerate() {
            if let TokenTree::Group(group) = token {
                self.macro_paths_with_reviewed_self(group.stream(), reviewed_self);
            }
            if self.boundary == RELEASE_WORKTREE_OWNERSHIP
                && let TokenTree::Literal(value) = token
                && let Ok(literal) =
                    syn::parse2::<syn::LitStr>(TokenStream::from(TokenTree::Literal(value.clone())))
            {
                self.literal(&literal);
            }
            let TokenTree::Ident(first) = token else {
                continue;
            };
            if (self.boundary == RELEASE_WORKTREE_OWNERSHIP || hardened_boundary(self.boundary))
                && matches!(first.to_string().as_str(), "include" | "macro_rules")
                && matches!(tokens.get(index + 1), Some(TokenTree::Punct(mark)) if mark.as_char() == '!')
            {
                self.violations.insert("generated module source".into());
            }
            if self.boundary == PURE_BUSINESS
                && ((pure_effect_macro(&first.to_string())
                    && matches!(tokens.get(index + 1), Some(TokenTree::Punct(mark)) if mark.as_char() == '!'))
                    || (pure_path_observes_files(&first.to_string())
                        && matches!(index.checked_sub(1).and_then(|i| tokens.get(i)), Some(TokenTree::Punct(mark)) if mark.as_char() == '.')))
            {
                self.violations.insert(first.to_string());
            }
            let guarded_root = self.boundary == RELEASE_WORKTREE_OWNERSHIP
                && matches!(
                    first.to_string().as_str(),
                    "std" | "super" | "crate" | "cockpit_cli" | "cockpit_git" | "cockpit_isolation"
                );
            if !guarded_root
                && index.checked_sub(2).is_some_and(|previous| {
                    matches!(&tokens[previous..index], [TokenTree::Punct(a), TokenTree::Punct(b)]
                    if a.as_char() == ':' && b.as_char() == ':')
                })
            {
                continue;
            }
            let mut parts = vec![first.to_string()];
            for next in tokens[index + 1..].as_chunks::<3>().0 {
                match next {
                    [
                        TokenTree::Punct(a),
                        TokenTree::Punct(b),
                        TokenTree::Ident(part),
                    ] if a.as_char() == ':' && b.as_char() == ':' => {
                        parts.push(part.to_string());
                    }
                    _ => break,
                }
            }
            if parts.len() > 1 {
                let exact_exported_self = reviewed_self.is_some_and(|name| {
                    parts.iter().map(String::as_str).eq(["crate", name])
                        && index.checked_sub(1).is_some_and(|previous| matches!(&tokens[previous], TokenTree::Punct(mark) if mark.as_char() == '$'))
                        && matches!(tokens.get(index + 4), Some(TokenTree::Punct(mark)) if mark.as_char() == '!')
                });
                if !exact_exported_self {
                    self.path(&parts, false);
                }
            }
        }
    }

    fn import(&mut self, tree: &UseTree, prefix: &mut Vec<String>) {
        match tree {
            UseTree::Path(path) => {
                prefix.push(path.ident.to_string());
                self.import(&path.tree, prefix);
                prefix.pop();
            }
            UseTree::Group(group) => {
                for item in &group.items {
                    self.import(item, prefix);
                }
            }
            UseTree::Name(name) => self.import_leaf(prefix, &name.ident.to_string()),
            UseTree::Rename(rename) => {
                if self.boundary == RELEASE_WORKTREE_OWNERSHIP
                    && prefix.iter().any(|part| part == "candidate_version_rule")
                {
                    self.violations
                        .insert("candidate_version_rule macro import alias".into());
                }
                self.import_leaf(prefix, &rename.ident.to_string());
            }
            UseTree::Glob(_) => self.import_leaf(prefix, "*"),
        }
    }

    fn import_leaf(&mut self, prefix: &mut Vec<String>, name: &str) {
        if name == "self" && !prefix.is_empty() {
            self.path(prefix, true);
        } else {
            prefix.push(name.into());
            self.path(prefix, true);
            prefix.pop();
        }
    }
}

impl<'ast> Visit<'ast> for Check<'_> {
    fn visit_attribute(&mut self, attribute: &'ast syn::Attribute) {
        if scoped_read_boundary(self.boundary) && !attribute.path().is_ident("cfg") {
            self.violations.insert("unreviewed reader attribute".into());
        }
        syn::visit::visit_attribute(self, attribute);
    }

    fn visit_item(&mut self, item: &'ast syn::Item) {
        if scoped_read_boundary(self.boundary) {
            let attributes = match item {
                syn::Item::Enum(item) => &item.attrs,
                syn::Item::Fn(item) => &item.attrs,
                syn::Item::Impl(item) => &item.attrs,
                syn::Item::Mod(item) => &item.attrs,
                syn::Item::Struct(item) => &item.attrs,
                syn::Item::Use(item) => &item.attrs,
                _ => {
                    self.violations.insert("unreviewed reader item".into());
                    return;
                }
            };
            if scoped_read_test_only(attributes) {
                return;
            }
            if matches!(item, syn::Item::Mod(_)) {
                self.violations.insert("nested reader module".into());
                return;
            }
        }
        syn::visit::visit_item(self, item);
    }

    fn visit_impl_item_fn(&mut self, item: &'ast syn::ImplItemFn) {
        if !scoped_read_boundary(self.boundary) || !scoped_read_test_only(&item.attrs) {
            syn::visit::visit_impl_item_fn(self, item);
        }
    }

    fn visit_expr_method_call(&mut self, item: &'ast syn::ExprMethodCall) {
        if self.boundary == PURE_BUSINESS && pure_path_observes_files(&item.method.to_string()) {
            self.violations.insert(item.method.to_string());
        }
        if !scoped_read_boundary(self.boundary) {
            syn::visit::visit_expr_method_call(self, item);
            return;
        }
        let method = item.method.to_string();
        let allowed = match self.boundary {
            DOCUMENT_READER => matches!(
                method.as_str(),
                "as_os_str"
                    | "is_empty"
                    | "components"
                    | "all"
                    | "read"
                    | "custom_flags"
                    | "open_with"
                    | "metadata"
                    | "is_file"
                    | "read_to_string"
            ),
            BUDGET_PRESENCE => budget_presence_method_allowed(&method),
            _ => true,
        };
        if !allowed {
            self.violations
                .insert(format!("unreviewed reader method {}", item.method));
        }
        syn::visit::visit_expr_method_call(self, item);
    }

    fn visit_expr_unsafe(&mut self, item: &'ast syn::ExprUnsafe) {
        if self.boundary == PURE_BUSINESS {
            self.violations
                .insert("unsafe pure business operation".into());
        }
        if scoped_read_boundary(self.boundary) {
            self.violations.insert("unsafe reader operation".into());
        }
        syn::visit::visit_expr_unsafe(self, item);
    }

    fn visit_visibility(&mut self, _: &'ast syn::Visibility) {}

    fn visit_lit_str(&mut self, literal: &'ast syn::LitStr) {
        self.literal(literal);
    }

    fn visit_item_use(&mut self, item: &'ast ItemUse) {
        if self.boundary == PURE_BUSINESS && scoped_read_test_only(&item.attrs) {
            return;
        }
        self.import(&item.tree, &mut Vec::new());
    }

    fn visit_path(&mut self, path: &'ast syn::Path) {
        let parts = path
            .segments
            .iter()
            .map(|segment| segment.ident.to_string())
            .collect::<Vec<_>>();
        if parts.len() > 1 || path.leading_colon.is_some() {
            self.path(&parts, false);
        }
        syn::visit::visit_path(self, path);
    }

    fn visit_item_impl(&mut self, item: &'ast syn::ItemImpl) {
        if self.boundary == COLLABORATION_APPLICATION
            && item.trait_.is_none()
            && matches!(item.self_ty.as_ref(), syn::Type::Path(path) if path.path.segments.last().is_some_and(|segment| segment.ident == "CoordinationStore"))
        {
            self.violations
                .insert("inherent Collaboration methods on CoordinationStore".into());
        }
        syn::visit::visit_item_impl(self, item);
    }

    fn visit_item_mod(&mut self, item: &'ast ItemMod) {
        if self.boundary == PURE_BUSINESS {
            if item.content.is_some()
                && scoped_read_test_only(&item.attrs)
                && !item.attrs.iter().any(|attribute| {
                    attribute.path().is_ident("path") || attribute.path().is_ident("cfg_attr")
                })
            {
                return;
            }
            if item
                .attrs
                .iter()
                .any(|attribute| attribute.path().is_ident("cfg_attr"))
            {
                self.violations
                    .insert("conditional pure module source".into());
            }
            for attribute in item
                .attrs
                .iter()
                .filter(|attribute| attribute.path().is_ident("path"))
            {
                let valid = match &attribute.meta {
                    syn::Meta::NameValue(syn::MetaNameValue {
                        value:
                            syn::Expr::Lit(syn::ExprLit {
                                lit: syn::Lit::Str(path),
                                ..
                            }),
                        ..
                    }) => {
                        let path = path.value();
                        item.content.is_none()
                            && self.module.len() == self.file_module_depth
                            && path.strip_suffix(".rs").is_some_and(|base| {
                                !base.is_empty()
                                    && base
                                        .bytes()
                                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
                            })
                    }
                    _ => false,
                };
                if !valid {
                    self.violations.insert("nonlocal pure module source".into());
                }
            }
            self.module.push(item.ident.to_string());
            syn::visit::visit_item_mod(self, item);
            self.module.pop();
            return;
        }
        if item.attrs.iter().any(|attribute| {
            attribute.path().is_ident("path") || attribute.path().is_ident("cfg_attr")
        }) {
            let approved = (self.module.len() == self.file_module_depth)
                .then_some(self.relative)
                .flatten()
                .and_then(|source| reviewed_module_sources::explicit_child(source, item));
            if let Some(child) = approved {
                if self.referenced.contains(&child) {
                    self.violations
                        .insert(format!("duplicate explicit module {}", item.ident));
                } else {
                    self.referenced.push(child);
                }
            } else {
                self.violations.insert(format!(
                    "nonstandard source location for module {}",
                    item.ident
                ));
            }
        }
        self.module.push(item.ident.to_string());
        syn::visit::visit_item_mod(self, item);
        self.module.pop();
    }

    fn visit_item_foreign_mod(&mut self, item: &'ast syn::ItemForeignMod) {
        if self.boundary == PURE_BUSINESS {
            self.violations
                .insert("foreign pure business interface".into());
        }
        syn::visit::visit_item_foreign_mod(self, item);
    }

    fn visit_item_extern_crate(&mut self, item: &'ast syn::ItemExternCrate) {
        let name = item.ident.to_string();
        if self.boundary == PURE_BUSINESS {
            self.path(std::slice::from_ref(&name), true);
            return;
        }
        if if hardened_boundary(self.boundary) {
            forbidden_hardened_path(self.boundary, std::slice::from_ref(&name))
        } else {
            !EXTERNAL.contains(&name.as_str())
        } {
            self.violations
                .insert(format!("extern crate {}", item.ident));
        }
    }

    fn visit_item_macro(&mut self, item: &'ast syn::ItemMacro) {
        if (hardened_boundary(self.boundary) || self.boundary == RELEASE_WORKTREE_OWNERSHIP)
            && self.relative.is_some_and(|path| {
                reviewed_module_sources::reviewed_macro(path, &self.module, item)
            })
        {
            let name = item
                .ident
                .as_ref()
                .expect("registered macro name")
                .to_string();
            if !self
                .registered_macro_names
                .insert(format!("{}::{name}", self.module.join("::")))
            {
                self.violations
                    .insert(format!("duplicate registered macro {name}"));
            }
            let exact_exported_intake = self.relative
                == Some("crates/cockpit-core/src/governance/work_item_intake_rule.rs")
                && name == "work_item_intake_admission";
            self.macro_paths_with_reviewed_self(
                item.mac.tokens.clone(),
                exact_exported_intake.then_some(name.as_str()),
            );
            return;
        }
        syn::visit::visit_item_macro(self, item);
    }

    fn visit_macro(&mut self, item: &'ast syn::Macro) {
        if self.boundary == PURE_BUSINESS {
            if item
                .path
                .segments
                .last()
                .is_some_and(|segment| pure_effect_macro(&segment.ident.to_string()))
            {
                self.violations.insert(
                    item.path
                        .segments
                        .last()
                        .expect("macro path")
                        .ident
                        .to_string(),
                );
            }
            self.macro_paths(item.tokens.clone());
            syn::visit::visit_macro(self, item);
            return;
        }
        if scoped_read_boundary(self.boundary) && !item.path.is_ident("matches") {
            self.violations.insert("unreviewed reader macro".into());
        }
        if item
            .path
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "include" || segment.ident == "macro_rules")
        {
            self.violations.insert("generated module source".into());
        }
        self.macro_paths(item.tokens.clone());
        syn::visit::visit_macro(self, item);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pure_business_accepts_values_and_rejects_ambient_syntax() {
        let source = r#"
            use std::{collections::BTreeSet, path::PathBuf};
            fn path_value() -> PathBuf { PathBuf::from("value").join("name") }
            fn borrowed(value: &String) -> &[String] {
                std::slice::from_ref(std::convert::identity(value))
            }
            #[cfg(test)] use std::sync::{Mutex, atomic::AtomicUsize};
            macro_rules! values { () => { vec![1, 2] } }
            #[cfg(test)] mod tests { use std::fs; }
        "#;
        assert!(check_source(source, PURE_BUSINESS, &[]).is_ok());
        for source in [
            "use std::fs;",
            "use std::process;",
            "use std::env;",
            "use std::sync::Mutex;",
            "use std::convert::*;",
            "use std::slice::*;",
            "use cap_std::fs::Dir;",
            "fn observe(path: std::path::PathBuf) { let _ = path.exists(); }",
        ] {
            assert!(
                check_source(source, PURE_BUSINESS, &[]).is_err(),
                "{source}"
            );
        }
    }

    #[test]
    fn rejects_imports_reexports_and_qualified_callbacks() {
        for (boundary, source, edge) in [
            (
                REPORT,
                "pub use crate::{local_repository_gates as runner};",
                "crate::local_repository_gates",
            ),
            (
                REPORT,
                "fn report() { crate::relay::run(); }",
                "crate::relay::run",
            ),
            (
                REPORT,
                "fn report() { json!({\"status\": crate::local_repository_gates::run()}); }",
                "crate::local_repository_gates::run",
            ),
            (SELECTION, "use super::*;", "super::*"),
            (
                SELECTION,
                "fn select() { super::validate_hosted_package_coverage(); }",
                "super::validate_hosted_package_coverage",
            ),
            (
                TARGET_PLAN,
                "use crate::workspace_package_runner::{run as execute};",
                "crate::workspace_package_runner::run",
            ),
        ] {
            let error = check_source(source, boundary, boundary).unwrap_err();
            assert!(error.contains(edge), "{error}");
        }
    }

    #[test]
    fn rejects_resource_ownership_policy_in_the_storage_adapter() {
        for rule in [
            "fn assess() { let mode = cockpit_protocol::ResourceClaimMode::Exclusive; }",
            "fn assess() { let result = CoordinationError::ResourceConflict(String::new()); }",
        ] {
            assert!(check_source(rule, COORDINATION_STORAGE, COORDINATION_STORAGE).is_err());
        }
    }

    #[test]
    fn guards_source_inventory_and_pure_candidate_modules() {
        for (boundary, source, edge) in [
            (
                ISOLATION_CHECKOUT,
                "use crate::run_isolation_manifest as cli;",
                "crate::run_isolation_manifest",
            ),
            (
                CANDIDATE_REGISTRATION,
                "use super::CandidatePlan as adapter;",
                "super::CandidatePlan",
            ),
            (
                CANDIDATE_ASSESSMENT,
                "fn collect() { super::execute_gate(); }",
                "super::execute_gate",
            ),
            (
                CANDIDATE_ASSESSMENT,
                "use std::{process::Command as Child};",
                "std::process::Command",
            ),
        ] {
            let rejected = check_source(source, boundary, boundary).unwrap_err();
            assert!(rejected.contains(edge), "{rejected}");
        }
        assert!(
            check_source(
                "use super::registration::PlannedGate; pub(in crate::repository_gate_inventory) struct BatchReport;",
                CANDIDATE_ASSESSMENT,
                CANDIDATE_ASSESSMENT,
            )
            .is_ok()
        );
    }

    #[test]
    fn allows_portable_dependencies_and_internal_paths() {
        let diagnostic = &["repository_gate_report", "diagnostic"];
        assert!(check_source(
            "use std::{fs as files, path::Path}; fn write() { super::write_report_bytes_atomically(); }",
            REPORT,
            diagnostic
        ).is_ok());
        assert!(
            check_source(
                "use super::target_plan::workspace_member_root; mod tests { use super::*; }",
                SELECTION,
                SELECTION
            )
            .is_ok()
        );
    }
}

#[cfg(test)]
mod hardened_tests {
    use super::*;

    #[test]
    fn protected_roles_reject_reverse_dependencies_and_concrete_effects() {
        let extension = "impl crate::CoordinationStore { fn authorize(&self) {} }";
        let error = check_source(
            extension,
            COLLABORATION_APPLICATION,
            COLLABORATION_APPLICATION,
        )
        .unwrap_err();
        assert!(error.contains("inherent Collaboration methods"));
        for (rule, source, edge) in [
            (
                COORDINATION_STORAGE,
                "use crate::collaboration as admission;",
                "crate::collaboration",
            ),
            (
                COORDINATION_STORAGE,
                "fn write() { crate::refresh_and_admit_collaboration_action(); }",
                "crate::refresh_and_admit_collaboration_action",
            ),
            (
                CLOSEOUT_RULES,
                "use std::{process::Command as Runner};",
                "std::process::Command",
            ),
            (
                CLOSEOUT_USE_CASE,
                "fn run() { crate::hosted_review_api::run(); }",
                "crate::hosted_review_api::run",
            ),
            (CLOSEOUT_USE_CASE, "use std::fs as journal;", "std::fs"),
            (
                CLOSEOUT_STORAGE,
                "use cockpit_agent::hosted_review_api as client;",
                "cockpit_agent::hosted_review_api",
            ),
        ] {
            let error = check_source(source, rule, rule).unwrap_err();
            assert!(error.contains(edge), "{error}");
        }
        assert!(
            check_source(
                "use std::fs::File;",
                COORDINATION_STORAGE,
                COORDINATION_STORAGE
            )
            .is_ok()
        );
        assert!(
            check_source(
                "use cockpit_protocol::superseded_review::ReviewState;",
                CLOSEOUT_USE_CASE,
                CLOSEOUT_USE_CASE
            )
            .is_ok()
        );
    }

    #[test]
    fn collaboration_accepts_only_the_exact_pure_backend_rule() {
        let scope = ["collaboration", "composition_supervision", "backend_rule"];
        let file =
            "crates/cockpit-repository/src/collaboration/composition_supervision/backend_rule.rs";
        let source = include_str!(
            "../../../../cockpit-repository/src/collaboration/composition_supervision/backend_rule.rs"
        );
        let check = |text: &str, file: &str| {
            check_source_at(text, COLLABORATION_APPLICATION, &scope, Some(file))
        };
        assert!(check(source, file).is_ok());
        let formatting = source.replace("!$unix || $linux", "!$unix   ||   $linux");
        let safe_neighbor = format!("{formatting}\nfn harmless_neighbor() -> bool {{ true }}");
        assert!(check(&safe_neighbor, file).is_ok());
        let unsafe_neighbor =
            format!("{formatting}\nimpl crate::CoordinationStore {{ fn attach() {{}} }}");
        assert!(
            check(&unsafe_neighbor, file)
                .unwrap_err()
                .contains("inherent Collaboration methods")
        );
        assert!(
            check(&format!("{source}\n{source}"), file)
                .unwrap_err()
                .contains("duplicate registered macro")
        );
        assert!(
            check_source_at(source, COLLABORATION_APPLICATION, &scope[..2], Some(file))
                .unwrap_err()
                .contains("generated module source")
        );
        for (modified, file) in [
            (
                source.to_owned(),
                "crates/cockpit-repository/src/collaboration/backend_rule.rs",
            ),
            (source.replace("!$unix || $linux", "true"), file),
            (
                source.replace("!$unix || $linux", "!$unix | | $linux"),
                file,
            ),
            (
                source.replace("!$unix || $linux", "(!$unix || $linux)"),
                file,
            ),
            (
                source.replace("supports_full_composition_supervision", "different_name"),
                file,
            ),
            (
                source.replace("!$unix || $linux", "include!(another_file)"),
                file,
            ),
            (
                source.replace("macro_rules!", "#[cfg(feature = \"extra\")] macro_rules!"),
                file,
            ),
        ] {
            let err = check(&modified, file).unwrap_err();
            assert!(err.contains("generated module source"), "{err}");
        }
    }

    #[test]
    fn governance_runtime_owns_repository_io_but_not_host_execution() {
        let scope = ["governance", "runtime", "effect"];
        let source = "use cockpit_git::GitRepository; use std::fs::File;";
        assert!(check_source(source, GOVERNANCE_RUNTIME, &scope).is_ok());
        assert!(check_source(source, GOVERNANCE_APPLICATION, &scope).is_err());
        for outside in [
            "use std::process::Command;",
            "use std::net::TcpStream;",
            "use cockpit_mcp::dispatch;",
            "use cockpit_cli::dispatch;",
        ] {
            assert!(
                check_source(outside, GOVERNANCE_RUNTIME, &scope).is_err(),
                "{outside}"
            );
        }
        assert!(require_runtime_test_attachment("#[cfg(test)] mod capacity_native_tests;").is_ok());
        assert!(require_runtime_test_attachment("mod capacity_native_tests;").is_err());
        assert!(
            require_runtime_test_attachment(
                r#"#[cfg(test)] #[path = "other.rs"] mod capacity_native_tests;"#
            )
            .is_err()
        );
    }

    #[test]
    fn exported_intake_admits_only_the_exact_reviewed_module_and_attributes() {
        let scope = ["governance", "work_item_intake_rule"];
        let relative = "crates/cockpit-core/src/governance/work_item_intake_rule.rs";
        let source =
            include_str!("../../../../cockpit-core/src/governance/work_item_intake_rule.rs");
        let check = |source: &str, relative: &str| {
            check_source_at(source, GOVERNANCE_DOMAIN, &scope, Some(relative))
        };
        assert!(check(source, relative).is_ok());
        for replacement in [
            "#[macro_export(local_inner_macros)]",
            "#[macro_export]\n#[allow(dead_code)]",
        ] {
            let altered = source.replace("#[macro_export]", replacement);
            assert!(check(&altered, relative).is_err());
        }
        assert!(check(&source.replace("0u8", "1u8"), relative).is_err());
        assert!(
            check(
                &source.replace(
                    "$crate::work_item_intake_admission!",
                    "$crate::unreviewed_other!"
                ),
                relative
            )
            .is_err()
        );
        assert!(
            check(
                &source.replace(
                    "$crate::work_item_intake_admission!",
                    "crate::work_item_intake_admission!"
                ),
                relative
            )
            .is_err()
        );
        assert!(check(source, "crates/cockpit-core/src/governance/foreign_rule.rs").is_err());
    }

    #[test]
    fn composition_scope_admits_only_the_exact_reviewed_pure_rules() {
        let scope = ["collaboration", "composition_scope_rule"];
        let path = "crates/cockpit-repository/src/collaboration/composition_scope_rule.rs";
        let actual = include_str!(
            "../../../../cockpit-repository/src/collaboration/composition_scope_rule.rs"
        );
        let check = |source: &str, scope: &[&str], path: &str| {
            check_source_at(source, COLLABORATION_APPLICATION, scope, Some(path))
        };
        assert!(check(actual, &scope, path).is_ok());
        let formatted = actual.replace("$common_participant ||", "$common_participant   ||");
        assert!(check(&formatted, &scope, path).is_ok());
        for modified in [
            actual.replace("$exact_current_claim && $armed && $stable_claim", "$armed"),
            actual.replace(
                "$exact_current_claim && $armed && $stable_claim",
                "$exact_current_claim && $armed && $stable_claim && include!(external_path)",
            ),
            actual.replace(
                "$exact_current_claim && $armed && $stable_claim",
                "$exact_current_claim && $armed && $stable_claim && std::fs::exists(file!())",
            ),
            actual.replace("(!$may_have_released || $exact_stop_proof)", "true"),
            actual.replace(
                "$parent_absent && $armed && $exact_predecessor",
                "$parent_absent && $armed",
            ),
            actual.replace(
                "$retained_predecessor && $successor_terminal",
                "$retained_predecessor",
            ),
            actual.replace(
                "$retained_predecessor && $successor_terminal",
                "std::process::abort()",
            ),
            actual.replace(
                "$common_participant || $conflicting_resource",
                "$common_participant",
            ),
            actual.replace(
                "$common_participant || $conflicting_resource",
                "include!(external_path)",
            ),
        ] {
            assert_ne!(modified, actual);
            assert!(
                check(&modified, &scope, path)
                    .unwrap_err()
                    .contains("generated module source")
            );
        }
        assert!(
            check(actual, &scope[..1], path)
                .unwrap_err()
                .contains("generated module source")
        );
        assert!(
            check(
                actual,
                &scope,
                "crates/cockpit-repository/src/collaboration/alternate.rs",
            )
            .unwrap_err()
            .contains("generated module source")
        );
        assert!(
            check(&format!("{actual}\n{actual}"), &scope, path)
                .unwrap_err()
                .contains("duplicate registered macro")
        );
    }

    #[test]
    fn registration_head_scope_rejects_unreviewed_rule_changes_and_aliases() {
        let scope = [
            "collaboration",
            "registration_head_scope",
            "registration_head_scope_rule",
        ];
        let path = "crates/cockpit-repository/src/collaboration/registration_head_scope/registration_head_scope_rule.rs";
        let actual = include_str!(
            "../../../../cockpit-repository/src/collaboration/registration_head_scope/registration_head_scope_rule.rs"
        );
        let check = |source: &str, scope: &[&str], path: &str| {
            check_source_at(source, COLLABORATION_APPLICATION, scope, Some(path))
        };
        assert!(check(actual, &scope, path).is_ok());
        for altered in [
            actual.replace(
                "$dependent || $shared_declaration || $shared_reservation",
                "false",
            ),
            actual.replace("!$unowned_or_unknown && !$blocking_impact", "true"),
        ] {
            assert_ne!(altered, actual);
            assert!(
                check(&altered, &scope, path)
                    .unwrap_err()
                    .contains("generated module source")
            );
        }
        assert!(
            check(actual, &scope[..2], path)
                .unwrap_err()
                .contains("generated module source")
        );
    }

    #[test]
    fn explicit_local_modules_are_checked_as_sources_and_cannot_escape() {
        let repo = tempfile::tempdir().unwrap();
        for source in [
            "std::include!(local_source);",
            "outer!(std::include!(local_source));",
        ] {
            assert!(
                check_source(source, COORDINATION_STORAGE, COORDINATION_STORAGE)
                    .unwrap_err()
                    .contains("generated module source")
            );
        }
        let parent = "crates/cockpit-repository/src/coordination_store.rs";
        let child = "crates/cockpit-repository/src/coordination_pause_request_rule.rs";
        let parent = repo.path().join(parent);
        fs::create_dir_all(parent.parent().unwrap()).unwrap();
        let child_path = repo.path().join(child);
        let ordinary =
            "#[path = \"coordination_pause_request_rule.rs\"] mod coordination_pause_request_rule;";
        fs::write(&parent, ordinary).unwrap();
        let check = || {
            check_file(
                &parent,
                COORDINATION_STORAGE,
                COORDINATION_STORAGE,
                Some(repo.path()),
            )
        };
        assert!(check().unwrap_err().contains(child));
        fs::write(&child_path, "fn decision() -> bool { true }").unwrap();
        check().unwrap();
        fs::write(&child_path, "use crate::collaboration;").unwrap();
        assert!(check().unwrap_err().contains("crate::collaboration"));
        fs::write(&child_path, "fn decision() -> bool { true }").unwrap();
        for source in [
            ordinary.replace(
                "coordination_pause_request_rule.rs",
                "../coordination_pause_request_rule.rs",
            ),
            ordinary.replace(
                "coordination_pause_request_rule.rs",
                "/coordination_pause_request_rule.rs",
            ),
            format!("#[cfg_attr(unix, path = \"other.rs\")] {ordinary}"),
            format!("mod nested {{ {ordinary} }}"),
            format!("{ordinary} {ordinary}"),
            ordinary.replace("coordination_pause_request_rule;", "collision;"),
        ] {
            fs::write(&parent, source).unwrap();
            assert!(check().is_err());
        }
        #[cfg(unix)]
        {
            fs::write(&parent, ordinary).unwrap();
            fs::remove_file(&child_path).unwrap();
            std::os::unix::fs::symlink(&parent, &child_path).unwrap();
            assert!(check().unwrap_err().contains("without links"));
        }
    }

    #[test]
    fn release_worktree_rule_name_does_not_authorize_changed_tokens() {
        for (relative, scope, altered) in [
            (
                "crates/cockpit-release/src/resume/receipt_replacement.rs",
                &["resume", "receipt_replacement"][..],
                "macro_rules! receipt_replacement { () => { ReceiptReplacement::Completed } }",
            ),
            (
                "crates/cockpit-release/src/published_predecessor/rule.rs",
                &["published_predecessor", "rule"][..],
                "macro_rules! predecessor_exit { () => { PublishedPredecessorExit::FirstRelease } }",
            ),
        ] {
            let result =
                check_source_at(altered, RELEASE_WORKTREE_OWNERSHIP, scope, Some(relative));
            assert!(result.unwrap_err().contains("generated module source"));
        }
    }

    #[test]
    fn release_worktree_ownership_inspects_the_existing_receipt_rule() {
        let scope = ["resume", "receipt_replacement"];
        let source = "macro_rules! receipt_replacement { () => { ReceiptReplacement::Completed } }";
        let relative = "crates/cockpit-release/src/resume/receipt_replacement.rs";
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let actual = fs::read_to_string(root.join(relative)).unwrap();
        assert!(
            check_source_at(&actual, RELEASE_WORKTREE_OWNERSHIP, &scope, Some(relative)).is_ok()
        );
        for (source, scope, expected) in [
            (source, &["new_module"][..], "generated module source"),
            (
                "macro_rules! receipt_replacement { () => { include!(other) } }",
                &scope[..],
                "generated module source",
            ),
            (
                "macro_rules! receipt_replacement { () => { ::std::process::Command::new(program) } }",
                &scope[..],
                "std::process::Command",
            ),
            (
                "macro_rules! receipt_replacement { () => { r#\"ls-files\"# } }",
                &scope[..],
                "Git checkout path enumeration",
            ),
        ] {
            let error = check_source(source, RELEASE_WORKTREE_OWNERSHIP, scope).unwrap_err();
            assert!(error.contains(expected), "{error}");
        }
    }

    #[test]
    fn release_worktree_ownership_inspects_the_exact_published_predecessor_rule() {
        let scope = ["published_predecessor", "rule"];
        let source =
            "macro_rules! predecessor_exit { () => { PublishedPredecessorExit::FirstRelease } }";
        let relative = "crates/cockpit-release/src/published_predecessor/rule.rs";
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let actual = fs::read_to_string(root.join(relative)).unwrap();
        assert!(
            check_source_at(&actual, RELEASE_WORKTREE_OWNERSHIP, &scope, Some(relative)).is_ok()
        );
        for (source, scope, expected) in [
            (
                source,
                &["published_predecessor"][..],
                "generated module source",
            ),
            (
                "macro_rules! unrecognized { () => { FirstRelease } }",
                &scope[..],
                "generated module source",
            ),
            (
                "macro_rules! predecessor_exit { () => { include!(other) } }",
                &scope[..],
                "generated module source",
            ),
            (
                "macro_rules! predecessor_exit { () => { ::std::process::Command::new(program) } }",
                &scope[..],
                "std::process::Command",
            ),
            (
                r##"macro_rules! predecessor_exit { () => { r#"ls-files"# } }"##,
                &scope[..],
                "Git checkout path enumeration",
            ),
        ] {
            let error = check_source(source, RELEASE_WORKTREE_OWNERSHIP, scope).unwrap_err();
            assert!(error.contains(expected), "{error}");
        }
    }

    #[test]
    fn release_worktree_ownership_inspects_exact_version_grammar_modules() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for (name, from, to) in [
            (
                "version_parser",
                "$expression
",
                "0
",
            ),
            ("version_rule", "0u64", "1u64"),
        ] {
            let relative = format!("crates/cockpit-release/src/published_predecessor/{name}.rs");
            let scope = ["published_predecessor", name];
            let actual = fs::read_to_string(root.join(&relative)).unwrap();
            assert!(
                check_source_at(&actual, RELEASE_WORKTREE_OWNERSHIP, &scope, Some(&relative))
                    .is_ok(),
                "{relative}"
            );
            assert!(actual.contains(from));
            let altered = actual.replacen(from, to, 1);
            assert!(
                check_source_at(
                    &altered,
                    RELEASE_WORKTREE_OWNERSHIP,
                    &scope,
                    Some(&relative)
                )
                .unwrap_err()
                .contains("generated module source")
            );
            assert!(
                check_source_at(
                    &actual,
                    RELEASE_WORKTREE_OWNERSHIP,
                    &["published_predecessor", "unreviewed"],
                    Some(&relative)
                )
                .unwrap_err()
                .contains("generated module source")
            );
        }
    }

    #[test]
    fn release_policy_cannot_take_checkout_inventory_back() {
        for (source, scope, expected) in [
            (
                "use std::{process::Command as Runner};",
                &["new_module"][..],
                "std::process::Command",
            ),
            (
                "use std::{process::Command, fs::read};",
                &["version_consistency", "candidate_policy"][..],
                "std::fs::read",
            ),
            (
                "use std::process::Command;",
                &["version_consistency", "candidate_policy"][..],
                "std::process::Command",
            ),
            (
                "fn decide() { super::cargo_metadata(); }",
                &["version_consistency", "candidate_policy"][..],
                "super::cargo_metadata",
            ),
            (
                "use crate::version_consistency::validate_source as observe;",
                &["version_consistency", "candidate_policy"][..],
                "crate::version_consistency::validate_source",
            ),
            (
                "fn lookup() { std::process::Command::new(\"git\").arg(\"rev-parse\"); }",
                &["version_consistency", "observation"][..],
                "Git candidate observation belongs in the CLI adapter",
            ),
            (
                "fn lookup() { std::process::Command::new(\"git\").arg(\"rev-parse\"); }",
                &["version_consistency"][..],
                "std::process::Command",
            ),
            (
                "fn inventory() { std::process::Command::new(\"git\").arg(\"ls-files\"); }",
                &["version_consistency"][..],
                "Git checkout path enumeration",
            ),
            (
                "use cockpit_cli::isolation_checkout::SourceCheckout;",
                &["lib"][..],
                "cockpit_cli::isolation_checkout::SourceCheckout",
            ),
        ] {
            let error = check_source(source, RELEASE_WORKTREE_OWNERSHIP, scope).unwrap_err();
            assert!(error.contains(expected), "{error}");
        }
        for source in [
            "use cockpit_release::version_consistency::{CandidateVersionTag, validate_source};",
            "fn x() { cockpit_release::version_consistency::validate_source(); }",
        ] {
            let error = check_source(source, CANDIDATE_VERSION_ADAPTER, CANDIDATE_VERSION_ADAPTER)
                .unwrap_err();
            assert!(
                error.contains("cockpit_release::version_consistency::validate_source"),
                "{error}"
            );
        }
        assert!(
            check_source(
                "fn x() { cockpit_release::version_consistency::CandidateVersionTag::parse(s); }",
                CANDIDATE_VERSION_ADAPTER,
                CANDIDATE_VERSION_ADAPTER,
            )
            .is_ok()
        );
        for (source, scope) in [
            ("fn name() { std::process::id(); }", &["resume"][..]),
            (
                "use std::process::Command;",
                &["version_consistency", "observation"][..],
            ),
            (
                "use super::{invalid, is_plain_semantic_version}; use crate::ReleaseError;",
                &["version_consistency", "candidate_policy"][..],
            ),
            ("use std::fs::read_dir;", &["manifest"][..]),
        ] {
            assert!(check_source(source, RELEASE_WORKTREE_OWNERSHIP, scope).is_ok());
        }
        assert!(
            check_source(
                "use std::{fs, process::Command};",
                ISOLATION_CHECKOUT,
                ISOLATION_CHECKOUT,
            )
            .is_ok()
        );
    }

    #[test]
    fn governance_domain_has_one_owner_in_the_actual_source() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        validate_governance(&root).unwrap();
    }

    #[test]
    fn rejects_host_or_work_item_authority_and_accepts_value_inputs() {
        let domain_scope = &["governance", "rule"];
        let app_scope = &["governance", "managed_git_effect"];
        for (boundary, scope, source, reason) in [
            (
                GOVERNANCE_DOMAIN,
                domain_scope,
                "use std::{fs as storage, collections::BTreeSet};",
                "std::fs",
            ),
            (
                GOVERNANCE_DOMAIN,
                domain_scope,
                "use crate::work_item_contract::Contract;",
                "crate::work_item_contract",
            ),
            (
                GOVERNANCE_APPLICATION,
                app_scope,
                "use cockpit_agent::github_rule_observation as host;",
                "cockpit_agent::github_rule_observation",
            ),
            (
                GOVERNANCE_APPLICATION,
                app_scope,
                "fn f() { crate::managed_git_effect_audit::open(); }",
                "crate::managed_git_effect_audit",
            ),
            (
                GOVERNANCE_APPLICATION,
                app_scope,
                "fn f() { super::super::workflow(); }",
                "super::super::workflow",
            ),
        ] {
            let error = check_source(source, boundary, scope).unwrap_err();
            assert!(error.contains(reason), "{error}");
        }
        assert!(
            check_source(
                "use crate::Digest; use super::assurance::Evidence;",
                GOVERNANCE_DOMAIN,
                domain_scope
            )
            .is_ok()
        );
        assert!(
            check_source(
                "use cockpit_core::governance::Policy; use super::audit::Port;",
                GOVERNANCE_APPLICATION,
                app_scope
            )
            .is_ok()
        );
        assert!(
            require_local_governance_module(
                &module_declarations("#[path = \"other.rs\"] mod governance;").unwrap(),
                "governance"
            )
            .is_err()
        );
    }

    #[test]
    fn document_reader_accepts_the_existing_borrowed_read_module() {
        let owner = include_str!("../../documentation_reader.rs");
        assert_eq!(
            check_scoped_read_attachment(owner, "scoped_read", "any(unix, all(windows, test))"),
            Ok(())
        );
        let source = include_str!("../../documentation_reader/scoped_read.rs");
        assert_eq!(
            check_source(source, DOCUMENT_READER, DOCUMENT_READER),
            Ok(())
        );
    }

    #[test]
    fn document_reader_rejects_direct_unscoped_dependencies() {
        for source in ["use std::fs;", "use cap_std::ambient_authority;"] {
            let error = check_source(source, DOCUMENT_READER, DOCUMENT_READER).unwrap_err();
            assert!(
                error.contains("dependency is outside the permitted module boundary"),
                "{error}"
            );
        }
    }

    #[test]
    fn budget_presence_accepts_the_existing_borrowed_metadata_module() {
        let owner = include_str!("../../documentation_budget.rs");
        assert_eq!(
            check_scoped_read_attachment(owner, "scoped_presence", "unix"),
            Ok(())
        );
        let source = include_str!("../../documentation_budget/scoped_presence.rs");
        assert_eq!(
            check_source(source, BUDGET_PRESENCE, BUDGET_PRESENCE),
            Ok(())
        );
    }

    #[test]
    fn gate_selection_includes_every_protected_module() {
        let manifest: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../tests/ci/repository_gate_manifest.json"
        ))
        .unwrap();
        let impact = manifest["gates"]
            .as_array()
            .unwrap()
            .iter()
            .find(|gate| gate["id"] == "ci_dependency_direction")
            .unwrap()["impactInputs"]
            .as_array()
            .unwrap();
        for path in [
            "crates/cockpit-cli/src/isolation_checkout.rs",
            "crates/cockpit-cli/src/isolation_checkout/**",
            "crates/cockpit-cli/src/candidate_version.rs",
            "crates/cockpit-cli/src/candidate_version/**",
            "crates/cockpit-release/src/**",
        ] {
            assert!(impact.iter().any(|value| value == path), "{path}");
        }
        for path in [
            "crates/cockpit-core/src/lib.rs",
            "crates/cockpit-core/src/governance.rs",
            "crates/cockpit-core/src/governance/**",
            "crates/cockpit-repository/src/lib.rs",
            "crates/cockpit-repository/src/governance.rs",
            "crates/cockpit-repository/src/governance/**",
            "crates/cockpit-protocol/src/lib.rs",
        ] {
            assert!(impact.iter().any(|value| value == path), "{path}");
        }
        for krate in PURE_BUSINESS_CRATES {
            let path = format!("crates/{krate}/src/**");
            assert!(impact.iter().any(|value| value == &path), "{path}");
        }
        for (krate, module, _) in HARDENED_MODULES {
            for suffix in [".rs", "/**"] {
                let path = format!("crates/{krate}/src/{module}{suffix}");
                assert!(impact.iter().any(|value| value == &path), "{path}");
            }
        }
    }
}
