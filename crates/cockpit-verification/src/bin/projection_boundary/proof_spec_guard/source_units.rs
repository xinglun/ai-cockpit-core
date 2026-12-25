use super::*;
use syn::visit::{self, Visit};

pub(crate) type SourceUnitInventory = BTreeMap<String, BTreeMap<String, SourceUnit>>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SourceUnit {
    pub(crate) kind: String,
    pub(crate) label: String,
    pub(crate) opaque: bool,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    group: Option<GroupSummary>,
}

impl SourceUnit {
    pub(crate) fn grouped_members(&self) -> usize {
        self.group.as_ref().map_or(0, |group| group.members)
    }

    pub(crate) fn grouped_opaque_members(&self) -> usize {
        self.group.as_ref().map_or(0, |group| group.opaque_members)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct GroupSummary {
    members: usize,
    opaque_members: usize,
    ordered_sha256: String,
}

#[derive(Serialize)]
struct GroupMember {
    kind: String,
    identity: String,
    opaque: bool,
}

#[derive(Default)]
struct Census {
    declarations: Vec<SourceUnit>,
    owners: Vec<usize>,
    groups: Vec<Vec<GroupMember>>,
}

impl Census {
    fn add(&mut self, kind: &str, label: impl Into<String>, opaque: bool) -> usize {
        let index = self.declarations.len();
        self.declarations.push(SourceUnit {
            kind: kind.into(),
            label: label.into(),
            opaque,
            group: None,
        });
        self.groups.push(Vec::new());
        index
    }

    fn group(&mut self, kind: &str, identity: impl Into<String>, opaque: bool) {
        let owner = *self
            .owners
            .last()
            .expect("file owner exists while visiting Rust");
        self.groups[owner].push(GroupMember {
            kind: kind.into(),
            identity: identity.into(),
            opaque,
        });
    }

    fn within(&mut self, owner: Option<usize>, visit: impl FnOnce(&mut Self)) {
        if let Some(owner) = owner {
            self.owners.push(owner);
            visit(self);
            self.owners.pop();
        } else {
            visit(self);
        }
    }

    fn finish(self) -> Result<BTreeMap<String, SourceUnit>, String> {
        self.declarations
            .into_iter()
            .zip(self.groups)
            .enumerate()
            .map(|(index, (mut unit, group))| {
                let label = &unit.label;
                let kind = &unit.kind;
                let mut id = format!("{index:06}:{kind}:{label}");
                if !group.is_empty() {
                    let summary = GroupSummary {
                        members: group.len(),
                        opaque_members: group.iter().filter(|member| member.opaque).count(),
                        ordered_sha256: format!(
                            "sha256:{:x}",
                            Sha256::digest(
                                serde_json::to_vec(&group).map_err(|error| error.to_string())?
                            )
                        ),
                    };
                    unit.opaque |= summary.opaque_members != 0;
                    id.push_str(&format!(
                        ":group:{}:{}",
                        summary.members, summary.ordered_sha256
                    ));
                    unit.group = Some(summary);
                }
                Ok((id, unit))
            })
            .collect()
    }
}

fn path_name(path: &syn::Path) -> String {
    let segments = path
        .segments
        .iter()
        .map(|segment| segment.ident.to_string())
        .collect::<Vec<_>>()
        .join("::");
    if path.leading_colon.is_some() {
        format!("::{segments}")
    } else {
        segments
    }
}

fn type_name(ty: &syn::Type) -> String {
    match ty {
        syn::Type::Path(path) => path_name(&path.path),
        syn::Type::Reference(reference) => format!(
            "&{}{}",
            if reference.mutability.is_some() {
                "mut "
            } else {
                ""
            },
            type_name(&reference.elem)
        ),
        syn::Type::Tuple(tuple) => format!(
            "({})",
            tuple
                .elems
                .iter()
                .map(type_name)
                .collect::<Vec<_>>()
                .join(",")
        ),
        syn::Type::Slice(slice) => format!("[{}]", type_name(&slice.elem)),
        syn::Type::Array(array) => format!("array<{}>", type_name(&array.elem)),
        syn::Type::Ptr(pointer) => format!(
            "*{} {}",
            if pointer.mutability.is_some() {
                "mut"
            } else {
                "const"
            },
            type_name(&pointer.elem)
        ),
        syn::Type::Never(_) => "!".into(),
        syn::Type::Infer(_) => "_".into(),
        _ => "non_path_type".into(),
    }
}

fn token_digest(tokens: &proc_macro2::TokenStream) -> String {
    format!("sha256:{:x}", Sha256::digest(tokens.to_string().as_bytes()))
}

fn macro_identity(value: &syn::Macro) -> String {
    let delimiter = match value.delimiter {
        syn::MacroDelimiter::Paren(_) => "paren",
        syn::MacroDelimiter::Brace(_) => "brace",
        syn::MacroDelimiter::Bracket(_) => "bracket",
    };
    format!(
        "{}:{delimiter}:{}",
        path_name(&value.path),
        token_digest(&value.tokens)
    )
}

fn use_tree_name(tree: &syn::UseTree) -> String {
    match tree {
        syn::UseTree::Path(path) => format!("{}::{}", path.ident, use_tree_name(&path.tree)),
        syn::UseTree::Name(name) => name.ident.to_string(),
        syn::UseTree::Rename(rename) => format!("{} as {}", rename.ident, rename.rename),
        syn::UseTree::Glob(_) => "*".into(),
        syn::UseTree::Group(group) => format!(
            "{{{}}}",
            group
                .items
                .iter()
                .map(use_tree_name)
                .collect::<Vec<_>>()
                .join(",")
        ),
    }
}

fn visibility_name(vis: &syn::Visibility) -> String {
    match vis {
        syn::Visibility::Public(_) => "pub".into(),
        syn::Visibility::Restricted(restricted) => format!("pub({})", path_name(&restricted.path)),
        syn::Visibility::Inherited => "private".into(),
    }
}

fn attribute_identity(attribute: &syn::Attribute) -> String {
    let path = path_name(attribute.path());
    match &attribute.meta {
        syn::Meta::List(list) => format!("{path}:{}", token_digest(&list.tokens)),
        syn::Meta::NameValue(value) => match &value.value {
            syn::Expr::Lit(value) => match &value.lit {
                syn::Lit::Str(value) => format!(
                    "{path}:sha256:{:x}",
                    Sha256::digest(value.value().as_bytes())
                ),
                syn::Lit::Int(value) => format!("{path}:{}", value),
                syn::Lit::Bool(value) => format!("{path}:{}", value.value()),
                _ => path,
            },
            _ => path,
        },
        _ => path,
    }
}

impl<'ast> Visit<'ast> for Census {
    fn visit_item(&mut self, item: &'ast syn::Item) {
        use syn::Item::*;
        let owner = match item {
            Const(x) => Some(self.add("const", x.ident.to_string(), false)),
            Enum(x) => Some(self.add("enum", x.ident.to_string(), false)),
            ExternCrate(x) => Some(self.add("extern_crate", x.ident.to_string(), false)),
            Fn(x) => Some(self.add("function", x.sig.ident.to_string(), false)),
            ForeignMod(_) => Some(self.add("foreign_module", "extern", true)),
            Impl(x) => {
                let target = type_name(&x.self_ty);
                let label = x.trait_.as_ref().map_or(target.clone(), |(_, path, _)| {
                    format!("{} for {target}", path_name(path))
                });
                Some(self.add("impl", label, false))
            }
            Macro(x) => x.ident.as_ref().map(|name| {
                self.add(
                    "macro_definition",
                    format!("{name}:{}", macro_identity(&x.mac)),
                    true,
                )
            }),
            Mod(x) => Some(self.add(
                if x.content.is_some() {
                    "inline_module"
                } else {
                    "external_module"
                },
                x.ident.to_string(),
                x.content.is_none(),
            )),
            Static(x) => Some(self.add("static", x.ident.to_string(), false)),
            Struct(x) => Some(self.add("struct", x.ident.to_string(), false)),
            Trait(x) => Some(self.add("trait", x.ident.to_string(), false)),
            TraitAlias(x) => Some(self.add("trait_alias", x.ident.to_string(), false)),
            Type(x) => Some(self.add("type", x.ident.to_string(), false)),
            Union(x) => Some(self.add("union", x.ident.to_string(), false)),
            Use(x) => {
                self.group(
                    "use",
                    format!(
                        "{} {}{}",
                        visibility_name(&x.vis),
                        if x.leading_colon.is_some() { "::" } else { "" },
                        use_tree_name(&x.tree)
                    ),
                    false,
                );
                None
            }
            Verbatim(tokens) => Some(self.add("opaque_item", token_digest(tokens), true)),
            _ => Some(self.add("unclassified_item", "unsupported_syn_item", true)),
        };
        self.within(owner, |census| visit::visit_item(census, item));
    }

    fn visit_item_macro(&mut self, item: &'ast syn::ItemMacro) {
        if item.ident.is_some() {
            for attribute in &item.attrs {
                self.visit_attribute(attribute);
            }
        } else {
            visit::visit_item_macro(self, item);
        }
    }

    fn visit_impl_item(&mut self, item: &'ast syn::ImplItem) {
        use syn::ImplItem::*;
        let owner = match item {
            Const(x) => Some(self.add("impl_const", x.ident.to_string(), false)),
            Fn(x) => Some(self.add("method", x.sig.ident.to_string(), false)),
            Type(x) => Some(self.add("impl_type", x.ident.to_string(), false)),
            Macro(_) => None,
            Verbatim(tokens) => Some(self.add("opaque_impl_item", token_digest(tokens), true)),
            _ => Some(self.add("unclassified_impl_item", "unsupported_syn_impl_item", true)),
        };
        self.within(owner, |census| visit::visit_impl_item(census, item));
    }

    fn visit_trait_item(&mut self, item: &'ast syn::TraitItem) {
        use syn::TraitItem::*;
        let owner = match item {
            Const(x) => Some(self.add("trait_const", x.ident.to_string(), false)),
            Fn(x) => Some(self.add("trait_method", x.sig.ident.to_string(), false)),
            Type(x) => Some(self.add("trait_type", x.ident.to_string(), false)),
            Macro(_) => None,
            Verbatim(tokens) => Some(self.add("opaque_trait_item", token_digest(tokens), true)),
            _ => Some(self.add(
                "unclassified_trait_item",
                "unsupported_syn_trait_item",
                true,
            )),
        };
        self.within(owner, |census| visit::visit_trait_item(census, item));
    }

    fn visit_foreign_item(&mut self, item: &'ast syn::ForeignItem) {
        use syn::ForeignItem::*;
        let owner = match item {
            Fn(x) => Some(self.add("foreign_function", x.sig.ident.to_string(), true)),
            Static(x) => Some(self.add("foreign_static", x.ident.to_string(), true)),
            Type(x) => Some(self.add("foreign_type", x.ident.to_string(), true)),
            Macro(_) => None,
            Verbatim(tokens) => Some(self.add("opaque_foreign_item", token_digest(tokens), true)),
            _ => Some(self.add(
                "unclassified_foreign_item",
                "unsupported_syn_foreign_item",
                true,
            )),
        };
        self.within(owner, |census| visit::visit_foreign_item(census, item));
    }

    fn visit_field(&mut self, field: &'ast syn::Field) {
        self.group(
            "field",
            format!(
                "{} {}:{}",
                visibility_name(&field.vis),
                field
                    .ident
                    .as_ref()
                    .map_or_else(|| "tuple".into(), ToString::to_string),
                type_name(&field.ty)
            ),
            false,
        );
        visit::visit_field(self, field);
    }

    fn visit_variant(&mut self, variant: &'ast syn::Variant) {
        self.group("variant", variant.ident.to_string(), false);
        visit::visit_variant(self, variant);
    }

    fn visit_macro(&mut self, value: &'ast syn::Macro) {
        let identity = macro_identity(value);
        if value.path.segments.last().is_some_and(|segment| {
            matches!(
                segment.ident.to_string().as_str(),
                "include" | "include_str" | "include_bytes"
            )
        }) {
            self.add("opaque_include", identity, true);
        } else {
            self.group("opaque_macro", identity, true);
        }
        visit::visit_macro(self, value);
    }

    fn visit_attribute(&mut self, attribute: &'ast syn::Attribute) {
        let path = path_name(attribute.path());
        let identity = attribute_identity(attribute);
        if matches!(path.as_str(), "cfg" | "cfg_attr" | "derive" | "path") {
            self.add(
                if path == "cfg" || path == "cfg_attr" {
                    "conditional_attribute"
                } else {
                    "structural_attribute"
                },
                identity,
                true,
            );
        } else {
            let inert = matches!(
                path.as_str(),
                "doc"
                    | "allow"
                    | "warn"
                    | "deny"
                    | "forbid"
                    | "expect"
                    | "inline"
                    | "cold"
                    | "must_use"
                    | "deprecated"
                    | "track_caller"
                    | "non_exhaustive"
                    | "rustfmt::skip"
            );
            self.group("attribute", identity, !inert);
        }
        visit::visit_attribute(self, attribute);
    }

    fn visit_expr(&mut self, expr: &'ast syn::Expr) {
        if let syn::Expr::Verbatim(tokens) = expr {
            self.group("opaque_expression", token_digest(tokens), true);
        }
        visit::visit_expr(self, expr);
    }

    fn visit_type(&mut self, ty: &'ast syn::Type) {
        if let syn::Type::Verbatim(tokens) = ty {
            self.group("opaque_type", token_digest(tokens), true);
        }
        visit::visit_type(self, ty);
    }

    fn visit_pat(&mut self, pat: &'ast syn::Pat) {
        if let syn::Pat::Verbatim(tokens) = pat {
            self.group("opaque_pattern", token_digest(tokens), true);
        }
        visit::visit_pat(self, pat);
    }
}

pub(crate) fn units(source: &str) -> Result<BTreeMap<String, SourceUnit>, String> {
    let parsed = syn::parse_file(source)
        .map_err(|error| format!("cannot inventory Rust declarations: {error}"))?;
    let mut census = Census::default();
    let root = census.add("file", "root", false);
    census.within(Some(root), |census| census.visit_file(&parsed));
    census.finish()
}

pub(crate) fn inventory(
    root: &Path,
    sources: &BTreeMap<String, String>,
) -> Result<SourceUnitInventory, String> {
    sources
        .iter()
        .map(|(path, digest)| {
            let file = root.join(path);
            if file.canonicalize().map_err(|error| error.to_string())? != file
                || !fs::symlink_metadata(&file)
                    .map_err(|error| error.to_string())?
                    .is_file()
            {
                return Err(format!(
                    "nonregular or aliased Rust source unit inventory: {path}"
                ));
            }
            let bytes = fs::read(file).map_err(|error| format!("{path}: {error}"))?;
            if format!("sha256:{:x}", Sha256::digest(&bytes)) != *digest {
                return Err(format!(
                    "Rust source changed during mechanical unit inventory: {path}"
                ));
            }
            let source = std::str::from_utf8(&bytes).map_err(|error| format!("{path}: {error}"))?;
            let units = units(source).map_err(|error| format!("{path}: {error}"))?;
            Ok((path.clone(), units))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn declarations_inside_existing_files_and_opaque_cfg_macro_changes_are_visible() {
        let original = "fn known() {}";
        let added = "fn known() {} fn omitted() {}";
        let mixed = r#"#[cfg(unix)] mod platform { trait T { fn f(&self); } struct S; impl T for S { fn f(&self) { let x = 1; generated!(x); } } } include!("generated.rs");"#;
        let original_units = units(original).unwrap();
        let added_units = units(added).unwrap();
        assert!(
            added_units
                .values()
                .any(|unit| unit.kind == "function" && unit.label == "omitted")
        );
        assert_ne!(original_units, added_units);
        let mixed_units = units(mixed).unwrap();
        for kind in [
            "conditional_attribute",
            "inline_module",
            "trait",
            "trait_method",
            "struct",
            "impl",
            "method",
            "opaque_include",
        ] {
            assert!(mixed_units.values().any(|unit| unit.kind == kind), "{kind}");
        }
        assert!(
            mixed_units
                .values()
                .any(|unit| unit.kind == "opaque_include"
                    && unit.label.starts_with("include:")
                    && unit.opaque)
        );
        let method = mixed_units
            .values()
            .find(|unit| unit.kind == "method")
            .unwrap();
        assert_eq!(method.grouped_members(), 1);
        assert_eq!(method.grouped_opaque_members(), 1);
        let more_macros =
            units(&mixed.replace("generated!(x);", "generated!(x); hidden!(x);")).unwrap();
        assert_eq!(mixed_units.len(), more_macros.len());
        assert_ne!(mixed_units, more_macros);
        let modified_method = more_macros
            .values()
            .find(|unit| unit.kind == "method")
            .unwrap();
        assert_eq!(modified_method.grouped_members(), 2);
        assert_eq!(modified_method.grouped_opaque_members(), 2);
        let reordered =
            units(&mixed.replace("generated!(x);", "hidden!(x); generated!(x);")).unwrap();
        assert_ne!(reordered, more_macros);
        assert_ne!(
            mixed_units,
            units(&mixed.replace("cfg(unix)", "cfg(windows)")).unwrap()
        );
        assert_ne!(
            mixed_units,
            units(&mixed.replace("generated!(x)", "generated!(2)")).unwrap()
        );
        assert!(units("fn missing_body(").is_err());
    }
}
