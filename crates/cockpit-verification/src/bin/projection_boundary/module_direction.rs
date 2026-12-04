use proc_macro2::{TokenStream, TokenTree};
use std::{collections::BTreeSet, fs, path::Path};
use syn::{ItemMod, ItemUse, UseTree, visit::Visit};

const REPORT: &[&str] = &["repository_gate_report"];
const SELECTION: &[&str] = &["workspace_package_runner", "package_selection"];
const ISOLATION_SOURCE: &[&str] = &["isolation_source"];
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

pub(super) fn validate(repo: &Path) -> Result<(), String> {
    for boundary in [
        REPORT,
        SELECTION,
        TARGET_PLAN,
        ISOLATION_SOURCE,
        CANDIDATE_REGISTRATION,
        CANDIDATE_ASSESSMENT,
    ] {
        let root = if boundary == ISOLATION_SOURCE {
            repo.join("crates/cockpit-release/src")
        } else {
            repo.join("crates/cockpit-cli/src")
        };
        let name = boundary.join("/");
        check_file(&root.join(format!("{name}.rs")), boundary, boundary)?;
        let children = root.join(&name);
        match fs::symlink_metadata(&children) {
            Ok(metadata) if metadata.is_dir() => check_directory(&children, boundary, boundary)?,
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

fn check_directory(path: &Path, boundary: &[&str], module: &[&str]) -> Result<(), String> {
    let entries = fs::read_dir(path)
        .map_err(|error| format!("{}: {error}", path.display()))?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<std::io::Result<BTreeSet<_>>>()
        .map_err(|error| format!("{}: {error}", path.display()))?;
    for entry in entries {
        let meta = fs::symlink_metadata(&entry)
            .map_err(|error| format!("{}: {error}", entry.display()))?;
        if meta.is_dir() {
            let name = entry
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(|| format!("invalid module directory {}", entry.display()))?;
            check_directory(&entry, boundary, &[module, &[name]].concat())?;
        } else if entry.extension().is_some_and(|extension| extension == "rs") {
            let name = entry
                .file_stem()
                .and_then(|name| name.to_str())
                .ok_or_else(|| format!("invalid module file {}", entry.display()))?;
            let mut scope = module.to_vec();
            if name != "mod" {
                scope.push(name);
            }
            check_file(&entry, boundary, &scope)?;
        }
    }
    Ok(())
}

fn check_file(path: &Path, boundary: &[&str], module: &[&str]) -> Result<(), String> {
    let metadata =
        fs::symlink_metadata(path).map_err(|error| format!("{}: {error}", path.display()))?;
    if !metadata.is_file() {
        return Err(format!(
            "{}: expected a regular Rust module",
            path.display()
        ));
    }
    let source =
        fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    check_source(&source, boundary, module).map_err(|error| format!("{}: {error}", path.display()))
}

fn check_source(source: &str, boundary: &[&str], module: &[&str]) -> Result<(), String> {
    let ast = syn::parse_file(source).map_err(|error| format!("parse Rust module: {error}"))?;
    let mut check = Check {
        boundary,
        module: module.iter().map(|name| (*name).into()).collect(),
        violations: BTreeSet::new(),
    };
    check.visit_file(&ast);
    if check.violations.is_empty() {
        Ok(())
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
}

impl Check<'_> {
    fn path(&mut self, path: &[String], import: bool) {
        let Some(first) = path.first().map(String::as_str) else {
            return;
        };
        let candidate_data = matches!(self.boundary, CANDIDATE_REGISTRATION | CANDIDATE_ASSESSMENT);
        let second = path.get(1).map(String::as_str);
        if candidate_data
            && ((first == "std" && second == Some("process"))
                || (first == "cockpit_verification" && second != Some("gate_plan")))
        {
            self.violations.insert(path.join("::"));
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

    fn macro_paths(&mut self, tokens: TokenStream) {
        let tokens: Vec<_> = tokens.into_iter().collect();
        for (index, token) in tokens.iter().enumerate() {
            if let TokenTree::Group(group) = token {
                self.macro_paths(group.stream());
            }
            let TokenTree::Ident(first) = token else {
                continue;
            };
            if index.checked_sub(2).is_some_and(|previous| {
                matches!(&tokens[previous..index], [TokenTree::Punct(a), TokenTree::Punct(b)]
                    if a.as_char() == ':' && b.as_char() == ':')
            }) {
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
                self.path(&parts, false);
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
            UseTree::Rename(rename) => self.import_leaf(prefix, &rename.ident.to_string()),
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
    fn visit_visibility(&mut self, _: &'ast syn::Visibility) {}

    fn visit_item_use(&mut self, item: &'ast ItemUse) {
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

    fn visit_item_mod(&mut self, item: &'ast ItemMod) {
        if item.attrs.iter().any(|attribute| {
            attribute.path().is_ident("path") || attribute.path().is_ident("cfg_attr")
        }) {
            self.violations.insert(format!(
                "nonstandard source location for module {}",
                item.ident
            ));
        }
        self.module.push(item.ident.to_string());
        syn::visit::visit_item_mod(self, item);
        self.module.pop();
    }

    fn visit_item_extern_crate(&mut self, item: &'ast syn::ItemExternCrate) {
        if !EXTERNAL.contains(&item.ident.to_string().as_str()) {
            self.violations
                .insert(format!("extern crate {}", item.ident));
        }
    }

    fn visit_macro(&mut self, item: &'ast syn::Macro) {
        if item.path.is_ident("include") || item.path.is_ident("macro_rules") {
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
    fn guards_source_inventory_and_pure_candidate_modules() {
        for (boundary, source, edge) in [
            (
                ISOLATION_SOURCE,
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
