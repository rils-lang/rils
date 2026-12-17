//! Source access follows import bindings before their canonical targets.
//! A public re-export may expose a public item from a private module, while a
//! private import must not expose even an otherwise public function.
use super::*;
use crate::{Span, analysis::SymbolKind};

struct AccessPath {
    canonical: String,
    inaccessible: Option<String>,
}

impl DeclarationTypeResolver {
    pub(crate) fn script_access(
        &self,
        module: &[String],
        path: &[String],
        span: Span,
    ) -> Option<crate::analysis::AnalysisDiagnostic> {
        let candidate = self
            .file_modules
            .script_at_path(&self.packages, module, path, span)?;
        // An explicit module or type alias in this scope can shadow a sibling script.
        for end in (1..=path.len()).rev() {
            if let Some(export) = self.resolve_export(module, &path[..end]) {
                let canonical: Vec<_> = export
                    .canonical_path
                    .split("::")
                    .map(str::to_owned)
                    .collect();
                return self
                    .file_modules
                    .script_at_path(&self.packages, &[], &canonical, span);
            }
        }
        Some(candidate)
    }

    pub fn data_path(
        &self,
        name: &str,
        module: &[String],
    ) -> Option<(&str, &crate::constant_data::DataItem)> {
        if self.data.is_empty() {
            return None;
        }
        let resolved = self.access_path(name, module, module, &mut HashSet::new())?;
        if resolved.inaccessible.is_some() {
            return None;
        }
        self.data.get(&resolved.canonical)
    }

    pub fn inaccessible_data(&self, name: &str, module: &[String]) -> Option<String> {
        if self.data.is_empty() {
            return None;
        }
        let resolved = self.access_path(name, module, module, &mut HashSet::new())?;
        self.data.get(&resolved.canonical)?;
        resolved.inaccessible
    }

    pub fn data_items(&self) -> impl Iterator<Item = (&String, &crate::constant_data::DataItem)> {
        self.data.items()
    }

    pub(crate) fn canonical_data(
        &self,
        path: &str,
    ) -> Option<(&str, &crate::constant_data::DataItem)> {
        self.data.get(path)
    }

    pub(super) fn evaluate_data(&mut self) {
        let results = self.data.evaluate(self);
        self.data.apply(results);
    }

    /// Source declarations eligible for per-execution module storage.
    pub fn module_let_declarations(&self) -> impl Iterator<Item = (Span, bool)> + '_ {
        self.module_lets
            .values()
            .map(|decl| (decl.span, decl.mutable))
    }

    pub(crate) fn module_let(
        &self,
        name: &str,
        module: &[String],
    ) -> Option<(&str, &[String], Span)> {
        if self.module_lets.is_empty() {
            return None;
        }
        let resolved = self.access_path(name, module, module, &mut HashSet::new())?;
        let (path, decl) = self.module_lets.get_key_value(&resolved.canonical)?;
        Some((path, &decl.owner, decl.span))
    }

    /// The defining binding itself, used for owned reads of qualified source paths.
    pub fn direct_module_let(&self, path: &str, module: &[String]) -> Option<Span> {
        let (canonical, owner, span) = self.module_let(path, module)?;
        (owner == module && canonical.rsplit("::").next() == path.rsplit("::").next())
            .then_some(span)
    }

    /// Module variables have exact-module visibility, including through import aliases.
    pub fn inaccessible_module_let(
        &self,
        name: &str,
        module: &[String],
        caller: &[String],
    ) -> Option<String> {
        let (path, owner, _) = self.module_let(name, module)?;
        (owner != caller).then(|| path.to_owned())
    }

    pub fn inaccessible_function_path(
        &self,
        name: &str,
        module: &[String],
        definition: Option<Span>,
    ) -> Option<String> {
        let resolved = self.access_path(name, module, module, &mut HashSet::new())?;
        if definition.is_none()
            && self.external_symbols.get(&resolved.canonical) == Some(&SymbolKind::Function)
        {
            return resolved.inaccessible;
        }
        let (span, kind) = self.symbols.get(&resolved.canonical)?;
        if *kind != SymbolKind::Function || definition.is_some_and(|definition| definition != *span)
        {
            return None;
        }
        resolved.inaccessible
    }

    pub fn inaccessible_import_path(
        &self,
        name: &str,
        module: &[String],
        reexport: Option<&crate::exports::ExportVisibility>,
    ) -> Option<String> {
        let segments = name.split("::").map(str::to_owned).collect::<Vec<_>>();
        if let Some(export) = self.resolve_export(module, &segments) {
            if self
                .module_lets
                .get(&export.canonical_path)
                .is_some_and(|decl| reexport.is_some() || decl.owner != module)
            {
                return Some(export.canonical_path.clone());
            }
            return reexport
                .is_some_and(|scope| !export.declaration_visibility.permits(scope))
                .then(|| export.canonical_path.clone());
        }
        let resolved = self.access_path(name, module, module, &mut HashSet::new())?;
        resolved.inaccessible.or_else(|| {
            // Access inside the declaring module does not grant permission to
            // publish a private declaration, including through an imported alias.
            (reexport.is_some_and(|scope| {
                self.private_paths
                    .get(&resolved.canonical)
                    .is_some_and(|v| !v.permits(scope))
            }) || self
                .module_lets
                .get(&resolved.canonical)
                .is_some_and(|decl| reexport.is_some() || decl.owner != module))
            .then_some(resolved.canonical)
        })
    }

    fn private_binding(&self, path: &str, caller: &[String]) -> Option<String> {
        if let Some(scope) = self.private_paths.get(path) {
            return (!scope.visible_from(caller)).then(|| path.to_owned());
        }
        // A glob introduces bindings without individual source declarations.
        let (owner, name) = path.rsplit_once("::").unwrap_or(("", path));
        if !self.globs.contains_key(owner) {
            return None;
        }
        let mut bindings = self
            .exports
            .get(owner)
            .into_iter()
            .flatten()
            .filter(|entry| entry.name == name)
            .peekable();
        if bindings.peek().is_some() {
            return (!bindings.any(|entry| entry.visibility.visible_from(caller)))
                .then(|| path.to_owned());
        }
        None
    }

    pub(super) fn inaccessible_source_binding(
        &self,
        path: &str,
        module: &[String],
    ) -> Option<String> {
        self.access_path(path, module, module, &mut HashSet::new())?
            .inaccessible
    }

    fn access_path(
        &self,
        name: &str,
        module: &[String],
        caller: &[String],
        visiting: &mut HashSet<String>,
    ) -> Option<AccessPath> {
        let segments = name.split("::").collect::<Vec<_>>();
        let pkg_root = self.packages.package_root(module);
        let mut scope = module.to_vec();
        let mut index = 0;
        while let Some(segment) = segments.get(index) {
            match *segment {
                "crate" => scope = pkg_root.to_vec(),
                "self" => {}
                "super" => {
                    if scope.len() <= pkg_root.len() {
                        return None;
                    }
                    scope.pop()?;
                }
                _ => break,
            }
            index += 1;
        }
        let first = *segments.get(index)?;
        let anchored = index > 0;
        if anchored && pkg_root.is_empty() && scope.is_empty() && self.packages.is_dependency(first)
        {
            return None;
        }
        let mut resolved = loop {
            if let Some(resolved) = self.access_member(&scope, first, caller, visiting) {
                break resolved;
            }
            if anchored || scope.len() <= pkg_root.len() {
                if !anchored
                    && !pkg_root.is_empty()
                    && (self.packages.can_access_root_package(pkg_root, first)
                        || self.external_symbols.contains_key(first))
                    && let Some(resolved) = self.access_member(&[], first, caller, visiting)
                {
                    break resolved;
                }
                return None;
            }
            scope.pop();
        };
        for segment in &segments[index + 1..] {
            if !self.is_module_path(&resolved.canonical) {
                return None;
            }
            let owner = resolved
                .canonical
                .split("::")
                .map(str::to_owned)
                .collect::<Vec<_>>();
            let next = self.access_member(&owner, segment, caller, visiting)?;
            resolved = AccessPath {
                canonical: next.canonical,
                inaccessible: resolved.inaccessible.or(next.inaccessible),
            };
        }
        Some(resolved)
    }

    fn access_member(
        &self,
        module: &[String],
        name: &str,
        caller: &[String],
        visiting: &mut HashSet<String>,
    ) -> Option<AccessPath> {
        let owner = module.join("::");
        let path = crate::exports::join_path(&owner, name);
        if self.symbols.contains_key(&path) {
            return Some(AccessPath {
                inaccessible: self.private_binding(&path, caller),
                canonical: path,
            });
        }
        if let Some(decl) = self.module_lets.get(&path) {
            return Some(AccessPath {
                inaccessible: (decl.owner != caller).then(|| path.clone()),
                canonical: path,
            });
        }
        if self.external_symbols.contains_key(&path) {
            return Some(AccessPath {
                canonical: path,
                inaccessible: None,
            });
        }
        // A mounted package or directory can supply a module without a source item.
        if self.is_module_path(&path) && self.exports.contains_key(&path) {
            return Some(AccessPath {
                inaccessible: self.private_binding(&path, caller),
                canonical: path,
            });
        }
        if !visiting.insert(path.clone()) {
            return None;
        }
        let result = self.access_import(module, name, caller, visiting);
        visiting.remove(&path);
        result.map(|mut result| {
            result.inaccessible = self.private_binding(&path, caller).or(result.inaccessible);
            result
        })
    }

    fn access_import(
        &self,
        module: &[String],
        name: &str,
        caller: &[String],
        visiting: &mut HashSet<String>,
    ) -> Option<AccessPath> {
        let owner = module.join("::");
        let mut selected: Option<AccessPath> = None;
        for (_, target, origin_package) in self
            .imports
            .get(&owner)
            .into_iter()
            .flatten()
            .filter(|(binding, _, _)| binding == name)
        {
            // The import's target is accessed at its declaration, not at every
            // consumer of a public re-export. The binding itself is checked above.
            let origin_module = origin_package.as_deref().map(|pkg| vec![pkg.to_owned()]);
            let lookup_module = origin_module.as_deref().unwrap_or(module);
            if let Some(candidate) =
                self.access_path(target, lookup_module, lookup_module, visiting)
            {
                if selected
                    .as_ref()
                    .is_some_and(|value| value.canonical != candidate.canonical)
                {
                    return None;
                }
                selected = Some(candidate);
            }
        }
        if selected.is_some() {
            return selected;
        }
        for (target, origin_package) in self.globs.get(&owner).into_iter().flatten() {
            let origin_module = origin_package.as_deref().map(|pkg| vec![pkg.to_owned()]);
            let lookup_module = origin_module.as_deref().unwrap_or(module);
            let Some(target) = self.access_path(target, lookup_module, lookup_module, visiting)
            else {
                continue;
            };
            if !self.is_module_path(&target.canonical) {
                continue;
            }
            let target_module = target
                .canonical
                .split("::")
                .map(str::to_owned)
                .collect::<Vec<_>>();
            let Some(mut candidate) = self.access_member(&target_module, name, caller, visiting)
            else {
                continue;
            };
            if self.module_lets.contains_key(&candidate.canonical) {
                continue;
            }
            // A glob imports exports, even when used inside the target's tree.
            let binding = crate::exports::join_path(&target.canonical, name);
            candidate.inaccessible = target
                .inaccessible
                .or_else(|| {
                    self.private_paths
                        .get(&binding)
                        .is_some_and(|v| !v.glob_visible_from(caller))
                        .then_some(binding)
                })
                .or(candidate.inaccessible);
            if selected
                .as_ref()
                .is_some_and(|value| value.canonical != candidate.canonical)
            {
                return None;
            }
            selected = Some(candidate);
        }
        selected
    }

    fn is_module_path(&self, path: &str) -> bool {
        let kind = self
            .symbols
            .get(path)
            .map(|(_, kind)| kind)
            .or_else(|| self.external_symbols.get(path));
        if let Some(kind) = kind {
            return *kind == SymbolKind::Module;
        }
        let (owner, name) = path.rsplit_once("::").unwrap_or(("", path));
        self.exports.get(owner).is_some_and(|items| {
            items
                .iter()
                .any(|item| item.name == name && item.target_module.as_deref() == Some(path))
        })
    }
}
