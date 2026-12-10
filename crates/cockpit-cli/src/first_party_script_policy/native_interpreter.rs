use std::collections::BTreeSet;
use syn::{
    Block, Expr, ExprMethodCall, ExprPath, Generics, Ident, Item, Lit, Path, Stmt, UseTree,
    ext::IdentExt,
    visit::{self, Visit},
};

#[derive(Clone, Copy, Default)]
struct Scope {
    std_shadowed: bool,
    imported_command: bool,
}

impl Scope {
    fn within<'a>(mut self, items: impl Iterator<Item = &'a Item> + Clone) -> Self {
        for item in items.clone() {
            if item_name(item).is_some_and(|name| name.unraw() == "std")
                && !matches!(item, Item::ExternCrate(item) if item.ident.unraw() == "std")
            {
                self.std_shadowed = true;
            }
            if let Item::Use(import) = item {
                let mut std_shadowed = self.std_shadowed;
                bindings(&import.tree, &mut Vec::new(), &mut |parts, name| {
                    if name == "std" && !parts.iter().map(String::as_str).eq(["std"]) {
                        std_shadowed = true;
                    }
                });
                self.std_shadowed = std_shadowed;
            }
        }
        let mut imports_std_command = false;
        let mut other_command_binding = false;
        for item in items {
            if item_name(item).is_some_and(|name| name.unraw() == "Command") {
                other_command_binding = true;
            }
            if let Item::Use(import) = item {
                let std_available = import.leading_colon.is_some() || !self.std_shadowed;
                bindings(&import.tree, &mut Vec::new(), &mut |parts, name| {
                    if name == "Command" {
                        if std_available
                            && parts
                                .iter()
                                .map(String::as_str)
                                .eq(["std", "process", "Command"])
                        {
                            imports_std_command = true;
                        } else {
                            other_command_binding = true;
                        }
                    }
                });
            }
        }
        self.imported_command =
            !other_command_binding && (imports_std_command || self.imported_command);
        self
    }

    fn with_generics(mut self, generics: &Generics) -> Self {
        for param in generics.type_params() {
            let name = param.ident.unraw();
            if name == "Command" {
                self.imported_command = false;
            }
            if name == "std" {
                self.std_shadowed = true;
            }
        }
        self
    }

    fn constructor(self, path: &Path) -> bool {
        let mut parts = path.segments.iter();
        if path.segments.iter().any(|part| !part.arguments.is_none()) {
            return false;
        }
        let Some(first) = parts.next() else {
            return false;
        };
        let name = first.ident.unraw();
        if name == "Command" && self.imported_command && path.leading_colon.is_none() {
            return parts.next().is_some_and(|part| part.ident.unraw() == "new")
                && parts.next().is_none();
        }
        name == "std"
            && (path.leading_colon.is_some() || !self.std_shadowed)
            && ["process", "Command", "new"].into_iter().all(|expected| {
                parts
                    .next()
                    .is_some_and(|part| part.ident.unraw() == expected)
            })
            && parts.next().is_none()
    }
}

fn item_name(item: &Item) -> Option<&Ident> {
    match item {
        Item::Const(item) => Some(&item.ident),
        Item::Enum(item) => Some(&item.ident),
        Item::ExternCrate(item) => {
            Some(item.rename.as_ref().map_or(&item.ident, |(_, alias)| alias))
        }
        Item::Fn(item) => Some(&item.sig.ident),
        Item::Mod(item) => Some(&item.ident),
        Item::Static(item) => Some(&item.ident),
        Item::Struct(item) => Some(&item.ident),
        Item::Trait(item) => Some(&item.ident),
        Item::TraitAlias(item) => Some(&item.ident),
        Item::Type(item) => Some(&item.ident),
        Item::Union(item) => Some(&item.ident),
        _ => None,
    }
}

fn bindings(tree: &UseTree, route: &mut Vec<String>, bind: &mut impl FnMut(&[String], &str)) {
    match tree {
        UseTree::Path(branch) => {
            route.push(branch.ident.unraw().to_string());
            bindings(&branch.tree, route, bind);
            route.pop();
        }
        UseTree::Name(leaf) if leaf.ident == "self" => {
            if let Some(name) = route.last() {
                bind(route, name);
            }
        }
        UseTree::Name(leaf) => {
            let name = leaf.ident.unraw().to_string();
            route.push(name.clone());
            bind(route, &name);
            route.pop();
        }
        UseTree::Rename(leaf) if leaf.ident == "self" => {
            bind(route, &leaf.rename.unraw().to_string())
        }
        UseTree::Rename(leaf) => {
            route.push(leaf.ident.unraw().to_string());
            bind(route, &leaf.rename.unraw().to_string());
            route.pop();
        }
        UseTree::Group(group) => {
            for branch in &group.items {
                bindings(branch, route, bind);
            }
        }
        UseTree::Glob(_) => {}
    }
}

struct Scanner {
    scope: Scope,
    findings: BTreeSet<String>,
}

impl Scanner {
    fn in_scope(&mut self, scope: Scope, visit: impl FnOnce(&mut Self)) {
        let previous = std::mem::replace(&mut self.scope, scope);
        visit(self);
        self.scope = previous;
    }

    fn direct_program(&self, launch: &ExprMethodCall) -> Option<String> {
        let method = launch.method.unraw();
        if !(method == "spawn" || method == "output" || method == "status") {
            return None;
        }
        let mut receiver = launch.receiver.as_ref();
        loop {
            receiver = match receiver {
                Expr::Paren(expr) => &expr.expr,
                Expr::Group(expr) => &expr.expr,
                Expr::MethodCall(call) => {
                    let method = call.method.unraw();
                    if ![
                        "arg",
                        "args",
                        "env",
                        "envs",
                        "env_remove",
                        "env_clear",
                        "current_dir",
                        "stdin",
                        "stdout",
                        "stderr",
                    ]
                    .into_iter()
                    .any(|expected| method == expected)
                    {
                        break;
                    }
                    &call.receiver
                }
                _ => break,
            };
        }
        let Expr::Call(constructor) = receiver else {
            return None;
        };
        let Expr::Path(ExprPath {
            path, qself: None, ..
        }) = constructor.func.as_ref()
        else {
            return None;
        };
        let Some(Expr::Lit(literal)) = constructor.args.first() else {
            return None;
        };
        let Lit::Str(program) = &literal.lit else {
            return None;
        };
        if constructor.args.len() != 1 || !self.scope.constructor(path) {
            return None;
        }
        let value = program.value();
        let name = super::command_name(&value).to_ascii_lowercase();
        let name = name.strip_suffix(".exe").unwrap_or(&name);
        super::is_known_interpreter(name).then(|| name.to_owned())
    }
}

impl<'ast> Visit<'ast> for Scanner {
    fn visit_item_mod(&mut self, module: &'ast syn::ItemMod) {
        if let Some((_, items)) = &module.content {
            let scope = Scope::default().within(items.iter());
            self.in_scope(scope, |this| visit::visit_item_mod(this, module));
        }
    }

    fn visit_block(&mut self, block: &'ast Block) {
        let scope = self
            .scope
            .within(block.stmts.iter().filter_map(|stmt| match stmt {
                Stmt::Item(item) => Some(item),
                _ => None,
            }));
        self.in_scope(scope, |this| visit::visit_block(this, block));
    }

    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        self.in_scope(self.scope.with_generics(&item.sig.generics), |this| {
            visit::visit_item_fn(this, item)
        });
    }

    fn visit_item_trait(&mut self, item: &'ast syn::ItemTrait) {
        self.in_scope(self.scope.with_generics(&item.generics), |this| {
            visit::visit_item_trait(this, item)
        });
    }

    fn visit_item_impl(&mut self, item: &'ast syn::ItemImpl) {
        self.in_scope(self.scope.with_generics(&item.generics), |this| {
            visit::visit_item_impl(this, item)
        });
    }

    fn visit_impl_item_fn(&mut self, item: &'ast syn::ImplItemFn) {
        self.in_scope(self.scope.with_generics(&item.sig.generics), |this| {
            visit::visit_impl_item_fn(this, item)
        });
    }

    fn visit_trait_item_fn(&mut self, item: &'ast syn::TraitItemFn) {
        self.in_scope(self.scope.with_generics(&item.sig.generics), |this| {
            visit::visit_trait_item_fn(this, item)
        });
    }

    fn visit_expr_method_call(&mut self, call: &'ast ExprMethodCall) {
        if let Some(program) = self.direct_program(call) {
            self.findings.insert(program);
        }
        visit::visit_expr_method_call(self, call);
    }
}

pub(super) fn direct_interpreters(source: &str) -> syn::Result<BTreeSet<String>> {
    if !source.contains("Command") {
        return Ok(BTreeSet::new());
    }
    let file = syn::parse_file(source)?;
    let mut scanner = Scanner {
        scope: Scope::default().within(file.items.iter()),
        findings: BTreeSet::new(),
    };
    scanner.visit_file(&file);
    Ok(scanner.findings)
}
