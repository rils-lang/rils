//! Lexical declaration identities for bodies copied across module boundaries.
use super::*;
use crate::{Span, analysis::SymbolKind};

impl DeclarationTypeResolver {
    /// Inference has already resolved this path. Looking it up relative to the
    /// hint's module could select a different declaration with the same name.
    pub(crate) fn inferred_declaration(&self, name: &str, kind: SymbolKind) -> Option<Span> {
        if let Some(&(span, found)) = self.symbols.get(name)
            && found == kind
            && span.start < span.end
        {
            return Some(span);
        }
        let module = name.rsplit_once("::").map_or("", |(module, _)| module);
        self.exports
            .get(module)?
            .iter()
            .find(|entry| {
                entry.canonical_path == name && entry.kind == kind && entry.span.is_some()
            })?
            .span
    }
    /// Identity of a visible type or trait import, retaining transparent aliases.
    pub fn imported_type_path(&self, path: &[String], module: &[String]) -> Option<&str> {
        let export = self.resolve_export(module, path)?;
        matches!(export.kind, SymbolKind::Type | SymbolKind::Trait)
            .then_some(export.canonical_path.as_str())
    }

    /// Resolve a type spelling without expanding a transparent alias.
    pub fn type_path_symbol(&self, name: &str, module: &[String]) -> Option<(Span, SymbolKind)> {
        let path = self.path(name, module, &mut HashSet::new());
        if let Some(symbol) = path.as_ref().and_then(|path| self.symbols.get(path)) {
            return Some(*symbol);
        }
        let segments = name.split("::").map(str::to_owned).collect::<Vec<_>>();
        crate::exports::module_candidates_in_package(&self.packages, module, &segments)
            .iter()
            .find_map(|path| self.symbols.get(path).copied())
    }

    pub(super) fn collect_symbol(&mut self, statement: &Stmt, module: &[String]) {
        let (name, span, kind) = match statement {
            Stmt::Let {
                kind: crate::ast::BindingKind::Static(_) | crate::ast::BindingKind::Const(_),
                pattern,
                ..
            } => {
                let Some((name, name_span, _)) = pattern.simple_binding() else {
                    return;
                };
                (name, name_span, SymbolKind::Variable)
            }
            Stmt::Function {
                name, name_span, ..
            } => (name.as_str(), *name_span, SymbolKind::Function),
            Stmt::Struct {
                name, name_span, ..
            }
            | Stmt::Enum {
                name, name_span, ..
            }
            | Stmt::TypeAlias {
                name, name_span, ..
            } => (name.as_str(), *name_span, SymbolKind::Type),
            Stmt::Trait {
                name, name_span, ..
            } => (name.as_str(), *name_span, SymbolKind::Trait),
            Stmt::Module {
                name, name_span, ..
            } => (name.as_str(), *name_span, SymbolKind::Module),
            _ => return,
        };
        self.symbols.insert(
            if matches!(kind, SymbolKind::Type | SymbolKind::Trait) {
                source_type_path(module, name)
            } else {
                crate::exports::join_path(&module.join("::"), name)
            },
            (span, kind),
        );
    }

    pub fn lexical_symbols(&self, module: &[String]) -> Vec<(String, Span, SymbolKind)> {
        let mut names = self
            .symbols
            .keys()
            .map(|path| path.rsplit("::").next().unwrap().to_owned())
            .collect::<HashSet<_>>();
        for depth in self.packages.package_root(module).len()..=module.len() {
            for (name, _, _) in self
                .imports
                .get(&module[..depth].join("::"))
                .into_iter()
                .flatten()
            {
                names.insert(name.clone());
            }
        }
        let mut result = names
            .into_iter()
            .filter_map(|name| {
                let path = self.declaration_path(
                    &name,
                    module,
                    &mut HashSet::new(),
                    DeclarationNamespace::Symbol,
                )?;
                let (span, kind) = self.symbols.get(&path)?;
                Some((name, *span, *kind))
            })
            .collect::<Vec<_>>();
        result.sort_by(|a, b| a.0.cmp(&b.0));
        result
    }
}
