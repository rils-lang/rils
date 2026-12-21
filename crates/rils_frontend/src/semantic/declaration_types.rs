//! Declaration types retain their defining module when used by later stages.

use std::collections::{HashMap, HashSet};

use crate::{
    Type,
    ast::{Program, Stmt, UseImportKind},
};

mod access;
mod associated_owner;
mod bound_identity;
mod bound_projections;
mod builtin_impls;
mod cache;
mod completion;
mod defaults;
mod deref;
mod derived_fields;
mod functions;
mod impl_matching;
pub(crate) use impl_matching::{ImplMatcher, associated_signature_bindings};
pub(crate) use receivers::resolve_impl_self;
mod incremental;
mod inheritance;
mod layout_contract;

mod members;
mod method_hover;
mod method_signature;
mod names;
mod normalization;
pub use names::source_type_path;
mod obligations;
mod pattern_fields;
pub(super) use pattern_fields::VariantShape;
mod projections;
mod receivers;
mod symbols;
mod traits;
mod variants;
mod visibility;

#[derive(Clone, Copy, PartialEq, Eq)]
enum DeclarationNamespace {
    Type,
    Function,
    Symbol,
}
pub use functions::GenericFunctionDeclaration;
pub use obligations::{SourceMethodId, TraitObligation};

/// Owned sums need both branch types even when only one branch is present.
/// Indexed aggregates carry these declarations recursively; references do not.
pub fn requires_storage_declaration(ty: &Type) -> bool {
    match ty {
        Type::Named { arguments, .. } => arguments.iter().all(Type::is_concrete_type),
        Type::Option(_) | Type::Result(_, _) => true,
        Type::Tuple(types) => types.iter().any(requires_storage_declaration),
        Type::Array { element, .. } | Type::ArrayParameter { element, .. } => {
            requires_storage_declaration(element)
        }
        _ => false,
    }
}

#[derive(Clone, Debug)]
struct ModuleLet {
    session_type: Option<Type>,
    owner: Vec<String>,
    span: crate::Span,
    mutable: bool,
}

#[derive(Clone, Debug)]
struct Alias {
    parameters: Vec<String>,
    bounds: HashMap<String, Vec<Type>>,
    target: Type,
    module: Vec<String>,
}

/// Shared resolution of nominal declaration paths and transparent aliases.
/// Generic variables remain variables; this table never invents a layout.
#[derive(Clone, Debug)]
pub struct DeclarationTypeResolver {
    pub(crate) identities: crate::database::DeclarationIdentities,
    exports: std::sync::Arc<crate::exports::ExportTable>,
    copy_types: crate::copy_types::CopyTypes,
    inline_layouts: crate::recursive_types::InlineLayouts,
    types: HashSet<String>,
    type_parameters: HashMap<String, defaults::TypeParameters>,
    exposed_types: HashMap<String, String>,
    aliases: HashMap<String, Alias>,
    imports: HashMap<String, Vec<(String, String, Option<String>)>>,
    globs: HashMap<String, Vec<(String, Option<String>)>>,
    private_paths: HashMap<String, crate::exports::ExportVisibility>,
    data: crate::constant_data::DataDeclarations,
    module_lets: HashMap<String, ModuleLet>,
    pub(crate) file_modules: std::sync::Arc<crate::source_file::FileModules>,
    functions: HashMap<String, crate::Span>,
    function_definitions: HashMap<crate::Span, GenericFunctionDeclaration>,
    traits: HashMap<String, traits::TraitDeclaration>,
    implementations: Vec<obligations::ImplementationDeclaration>,
    inherent_methods: Vec<receivers::InherentImplementation>,
    fields: HashMap<String, visibility::StructFields>,
    source_variants: HashMap<
        String,
        (
            super::VariantId<super::NominalOwner>,
            pattern_fields::VariantShape,
        ),
    >,
    pub(crate) packages: crate::exports::PackageScopes,
    host_types: HashSet<String>,
    host_flags: HashSet<String>,
    symbols: HashMap<String, (crate::Span, crate::analysis::SymbolKind)>,
    external_symbols: HashMap<String, crate::analysis::SymbolKind>,
    caches: cache::SharedCaches,
}

impl DeclarationTypeResolver {
    /// Attach identities from a registered source snapshot. Recovery-only text
    /// should use an ordinary resolver instead of borrowing another revision's IDs.
    pub fn retain_source_identities(&mut self, sources: &crate::SourceDatabase, program: &Program) {
        self.identities
            .extend(sources.declaration_identities(program));
    }

    pub(crate) fn inline_layouts(&self) -> &crate::recursive_types::InlineLayouts {
        &self.inline_layouts
    }

    pub fn copy_types(&self) -> &crate::copy_types::CopyTypes {
        &self.copy_types
    }

    /// Runtime host declarations carry the same identity-token Copy contract.
    pub fn extend_host_type(&mut self, name: &str, copy: bool) {
        let mut changed = self.types.insert(name.to_owned());
        if copy {
            changed |= self.host_types.insert(name.to_owned());
        }
        if changed {
            self.invalidate_caches();
        }
    }
    /// Host nominal types use the same canonical identities as source types.
    pub fn extend_host_contract(&mut self, host: &rils_host::HostContract) {
        let mut changed = false;
        for declaration in host.types() {
            changed |= self.host_types.insert(declaration.name.clone());
            changed |= self.types.insert(declaration.name.clone());
            if declaration
                .enum_definition
                .as_ref()
                .is_some_and(|definition| definition.flags)
            {
                changed |= self.host_flags.insert(declaration.name.clone());
            }
        }
        if changed {
            self.invalidate_caches();
        }
    }

    /// Whether a canonical path denotes a source type declaration.
    pub fn is_declared_type(&self, name: &str) -> bool {
        self.types.contains(name)
    }

    pub(crate) fn is_host_type(&self, name: &str) -> bool {
        self.host_types.contains(name)
    }

    /// Generic arity of a source type path before transparent alias expansion.
    pub fn type_parameter_count(&self, name: &str, module: &[String]) -> Option<usize> {
        let path = self.path(name, module, &mut HashSet::new())?;
        self.type_parameters
            .get(&path)
            .map(|declaration| declaration.parameters.len())
            .or_else(|| {
                (!self.is_declared_type(&path))
                    .then(|| crate::standard_library::builtin_named_declaration(&path))
                    .flatten()
                    .map(|declaration| declaration.type_parameters.len())
            })
    }

    pub fn resolve_module_path(&self, current: &[String], path: &[String]) -> Option<String> {
        self.resolve_module_path_in(&self.exports, current, path)
    }

    pub fn resolve_module_path_in(
        &self,
        exports: &crate::exports::ExportTable,
        current: &[String],
        path: &[String],
    ) -> Option<String> {
        crate::exports::resolve_module_path_in_package(
            exports,
            &self.packages,
            current,
            crate::SourceId::UNKNOWN,
            path,
        )
    }

    pub fn resolve_export(
        &self,
        current: &[String],
        path: &[String],
    ) -> Option<&crate::analysis::ExternalModuleExport> {
        self.resolve_export_in(&self.exports, current, path)
    }

    pub fn resolve_export_in<'a>(
        &self,
        exports: &'a crate::exports::ExportTable,
        current: &[String],
        path: &[String],
    ) -> Option<&'a crate::analysis::ExternalModuleExport> {
        crate::exports::resolve_export_in_package(
            exports,
            &self.packages,
            current,
            crate::SourceId::UNKNOWN,
            path,
        )
    }

    pub fn is_dependency_package(&self, name: &str) -> bool {
        self.packages.is_dependency(name)
    }

    pub fn dependency_packages(&self) -> impl Iterator<Item = &str> {
        self.packages.dependencies().iter().map(String::as_str)
    }

    pub fn package_for_source(&self, source: crate::SourceId) -> Option<&str> {
        self.packages.package_for_source(source)
    }

    pub fn package_root<'a>(&self, module: &'a [String]) -> &'a [String] {
        self.packages.package_root(module)
    }

    pub fn package_root_for(&self, module: &[String], source: crate::SourceId) -> Vec<String> {
        self.packages.package_root_for(module, source)
    }

    pub(crate) fn imported_value_type(&self, module: &[String], path: &[String]) -> Option<Type> {
        self.resolve_export(module, path)?.inferred_type.clone()
    }

    pub(crate) fn extend_exports(&mut self, exports: &crate::exports::ExportTable) {
        let bindings = std::sync::Arc::make_mut(&mut self.exports);
        for (module, entries) in exports {
            let destination = bindings.entry(module.clone()).or_default();
            if destination.is_empty() {
                destination.extend(entries.iter().cloned());
                continue;
            }
            let mut by_key =
                HashMap::<(String, String), Vec<usize>>::with_capacity(destination.len());
            for (index, existing) in destination.iter().enumerate() {
                by_key
                    .entry((existing.name.clone(), existing.canonical_path.clone()))
                    .or_default()
                    .push(index);
            }
            for entry in entries {
                let key = (entry.name.clone(), entry.canonical_path.clone());
                if let Some(slot) = by_key.get(&key).and_then(|indices| {
                    indices
                        .iter()
                        .copied()
                        .find(|&i| destination[i].visibility == entry.visibility)
                }) {
                    destination[slot] = entry.clone();
                } else {
                    let next = destination.len();
                    destination.push(entry.clone());
                    by_key.entry(key).or_default().push(next);
                }
            }
        }
        let mut types_changed = false;
        for (module, declarations) in exports {
            for export in declarations {
                if let Some(identity) = &export.external_function {
                    let (crate::analysis::ExternalFunction::Builtin(path)
                    | crate::analysis::ExternalFunction::Host(path)) = identity;
                    self.external_symbols
                        .insert(path.clone(), crate::analysis::SymbolKind::Function);
                    let mut owner = path.as_str();
                    while let Some((parent, _)) = owner.rsplit_once("::") {
                        self.external_symbols
                            .insert(parent.into(), crate::analysis::SymbolKind::Module);
                        owner = parent;
                    }
                }
                if matches!(
                    export.kind,
                    crate::analysis::SymbolKind::Type | crate::analysis::SymbolKind::Trait
                ) {
                    let canonical = export.canonical_path.clone();
                    // Catalog-only exports are native identities, not source declarations.
                    // Treating them as nominal source types would prevent Option/Result and
                    // primitive aliases from normalizing to their language representation.
                    if export.span.is_some()
                        || (crate::standard_library::builtin_type_name(&canonical).is_none()
                            && crate::standard_library::builtin_trait_name(&canonical).is_none())
                    {
                        types_changed |= self.types.insert(canonical);
                    }
                }
            }
            // A glob can introduce several declarations under one spelling.
            // Never pick whichever entry happened to be collected last.
            let mut exposed = HashMap::<&str, Option<&str>>::new();
            for export in &bindings[module] {
                if matches!(
                    export.kind,
                    crate::analysis::SymbolKind::Type | crate::analysis::SymbolKind::Trait
                ) {
                    exposed
                        .entry(&export.name)
                        .and_modify(|canonical| {
                            if *canonical != Some(export.canonical_path.as_str()) {
                                *canonical = None;
                            }
                        })
                        .or_insert(Some(&export.canonical_path));
                }
            }
            for (name, canonical) in exposed {
                let path = crate::exports::join_path(module, name);
                if let Some(canonical) = canonical {
                    if self.exposed_types.get(&path).map(String::as_str) != Some(canonical) {
                        self.exposed_types.insert(path, canonical.into());
                        types_changed = true;
                    }
                } else if self.exposed_types.remove(&path).is_some() {
                    types_changed = true;
                }
            }
        }
        if types_changed {
            self.invalidate_caches();
        }
    }

    pub fn from_programs<'a>(
        programs: impl IntoIterator<Item = (&'a [String], &'a Program)>,
    ) -> Self {
        Self::from_programs_in_packages(programs, Default::default())
    }

    pub fn from_project_programs<'a>(
        programs: impl IntoIterator<Item = (&'a [String], &'a Program)>,
        graph: &crate::ModuleGraph,
    ) -> Self {
        let programs = programs.into_iter().collect::<Vec<_>>();
        let mut packages = crate::exports::PackageScopes::for_graph(graph);
        if graph.modules().next().is_some() {
            let prelude_sources = programs
                .iter()
                .filter(|(module, _)| module.is_empty())
                .flat_map(|(_, program)| {
                    program
                        .statements
                        .iter()
                        .map(|statement| statement.span().source)
                })
                .filter(|source| {
                    *source != crate::SourceId::UNKNOWN
                        && graph.module_for_source(*source).is_none()
                })
                .collect();
            packages.set_prelude_sources(prelude_sources);
        }
        Self::from_programs_in_packages(programs, packages)
    }

    fn from_programs_in_packages<'a>(
        programs: impl IntoIterator<Item = (&'a [String], &'a Program)>,
        packages: crate::exports::PackageScopes,
    ) -> Self {
        let mut result = Self {
            packages,
            ..Default::default()
        };
        let programs = programs.into_iter().collect::<Vec<_>>();
        let mut exports = crate::exports::ExportTable::new();
        for (module, program) in &programs {
            if !module.is_empty()
                && let Some(statement) = program.statements.first()
            {
                let source = statement.span().source;
                result.symbols.entry(module.join("::")).or_insert((
                    crate::Span {
                        source,
                        start: 0,
                        end: 0,
                    },
                    crate::analysis::SymbolKind::Module,
                ));
            }
            result.collect(&program.statements, module);
            crate::exports::collect_package_exports(
                program,
                module,
                None,
                &mut exports,
                &result.packages,
            );
        }
        crate::exports::extend_builtin_types(&mut exports, &HashSet::new());
        crate::exports::resolve_package_reexports(
            &mut exports,
            programs.iter().copied(),
            &result.packages,
        );
        result.extend_exports(&exports);
        result.evaluate_data();
        result.copy_types = crate::copy_types::collect(&programs, &result);
        result.inline_layouts = crate::recursive_types::collect(&programs, &result);
        result
    }

    fn collect(&mut self, statements: &[Stmt], module: &[String]) {
        let namespace = module.join("::");
        for statement in statements {
            self.collect_symbol(statement, module);
            if let Stmt::Struct {
                name,
                generic_parameters,
                ..
            }
            | Stmt::Enum {
                name,
                generic_parameters,
                ..
            }
            | Stmt::Trait {
                name,
                generic_parameters,
                ..
            }
            | Stmt::TypeAlias {
                name,
                generic_parameters,
                ..
            } = statement
            {
                self.type_parameters.insert(
                    source_type_path(module, name),
                    defaults::TypeParameters {
                        parameters: generic_parameters.clone(),
                        module: module.to_vec(),
                    },
                );
            }
            if let Some(visibility) = statement.visibility().filter(|v| !v.is_public()) {
                let name = match statement {
                    Stmt::Let { pattern, .. } => pattern.simple_binding().map(|(name, _, _)| name),
                    Stmt::Struct { name, .. }
                    | Stmt::Enum { name, .. }
                    | Stmt::Trait { name, .. }
                    | Stmt::TypeAlias { name, .. }
                    | Stmt::Function { name, .. }
                    | Stmt::Module { name, .. } => Some(name.as_str()),
                    _ => None,
                };
                if let Some(name) = name {
                    self.private_paths.insert(
                        crate::exports::join_path(&namespace, name),
                        self.packages
                            .binding(&visibility, module, statement.span().source),
                    );
                }
            }
            match statement {
                Stmt::Let {
                    kind,
                    pattern,
                    type_annotation: Some(ty),
                    initializer,
                    ..
                } if *kind != crate::ast::BindingKind::Local => {
                    if let Some((name, name_span, mutable)) = pattern.simple_binding() {
                        self.data.insert(
                            crate::exports::join_path(&namespace, name),
                            module,
                            name_span,
                            kind.clone(),
                            mutable,
                            ty,
                            initializer,
                        );
                    }
                }
                Stmt::Let { pattern, .. } => {
                    pattern.for_each_binding(&mut |name, name_span, mutable| {
                        self.module_lets.insert(
                            crate::exports::join_path(&namespace, name),
                            ModuleLet {
                                session_type: None,
                                owner: module.to_vec(),
                                span: name_span,
                                mutable,
                            },
                        );
                    });
                }
                Stmt::Impl {
                    target,
                    trait_name: Some(trait_name),
                    trait_arguments,
                    generic_parameters,
                    associated_types,
                    methods,
                    span,
                    ..
                } => {
                    self.implementations
                        .push(obligations::ImplementationDeclaration {
                            builtin_id: None,
                            builtin_trait_key: None,
                            builtin_target_key: None,
                            target: target.clone(),
                            trait_type: Type::Named {
                                name: trait_name.clone(),
                                arguments: trait_arguments.clone(),
                            },
                            parameters: generic_parameters.clone(),
                            associated_types: associated_types.clone(),
                            methods: methods.iter().map(|method| method.name.clone()).collect(),
                            method_locations: methods
                                .iter()
                                .map(|method| {
                                    (
                                        method.name.clone(),
                                        (
                                            SourceMethodId::new(*span, trait_name, &method.name),
                                            method.name_span,
                                        ),
                                    )
                                })
                                .collect(),
                            method_parameters: methods
                                .iter()
                                .map(|method| {
                                    (method.name.clone(), method.generic_parameters.clone())
                                })
                                .collect(),
                            field_traits: derived_fields::for_implementation(
                                statements, target, trait_name, *span,
                            ),
                            derive_origin: derived_fields::is_derived(
                                statements, target, trait_name, *span,
                            )
                            .then_some(*span),
                            module: module.to_vec(),
                        });
                }
                Stmt::Trait {
                    name,
                    methods,
                    generic_parameters,
                    associated_types,
                    bounds,
                    ..
                } => {
                    let name = source_type_path(module, name);
                    self.types.insert(name.clone());
                    self.traits.insert(
                        name,
                        traits::TraitDeclaration {
                            parameters: generic_parameters.clone(),
                            methods: methods.clone(),
                            associated_types: associated_types.clone(),
                            bounds: bounds.clone(),
                        },
                    );
                }
                Stmt::Impl {
                    target,
                    trait_name: None,
                    generic_parameters,
                    methods,
                    span,
                    ..
                } => {
                    self.inherent_methods
                        .push(receivers::InherentImplementation {
                            span: *span,
                            parameters: generic_parameters.clone(),
                            target: target.clone(),
                            methods: methods
                                .iter()
                                .map(|method| {
                                    let scope = self.packages.binding(
                                        &method.visibility,
                                        module,
                                        method.name_span.source,
                                    );
                                    (
                                        method.name.clone(),
                                        method_signature::InherentMethod::new(method, scope),
                                    )
                                })
                                .collect(),
                            module: module.to_vec(),
                        });
                }
                Stmt::Function {
                    name, name_span, ..
                } => {
                    self.collect_function_definition(statement, module);
                    self.functions
                        .insert(crate::exports::join_path(&namespace, name), *name_span);
                }
                Stmt::Struct {
                    name,
                    name_span,
                    fields,
                    ..
                } => {
                    let name = source_type_path(module, name);
                    self.types.insert(name.clone());
                    self.fields.insert(
                        name.clone(),
                        visibility::StructFields {
                            name: name.into(),
                            declaration: *name_span,
                            members: fields
                                .iter()
                                .enumerate()
                                .map(|(index, field)| {
                                    let scope = self.packages.binding(
                                        &field.visibility,
                                        module,
                                        field.span.source,
                                    );
                                    (
                                        field.name.clone(),
                                        visibility::DeclaredField {
                                            index,
                                            span: field.span,
                                            visibility: field.visibility.clone(),
                                            scope,
                                        },
                                    )
                                })
                                .collect(),
                        },
                    );
                }
                Stmt::Enum {
                    name,
                    name_span,
                    variants,
                    ..
                } => {
                    let name = source_type_path(module, name);
                    let owner = super::NominalOwner::Source {
                        name: name.as_str().into(),
                        declaration: *name_span,
                    };
                    for (index, variant) in variants.iter().enumerate() {
                        self.source_variants.insert(
                            format!("{name}::{}", variant.name()),
                            (
                                super::VariantId {
                                    owner: owner.clone(),
                                    index,
                                    native: None,
                                },
                                pattern_fields::VariantShape::of(variant),
                            ),
                        );
                    }
                    self.types.insert(name);
                }
                Stmt::TypeAlias {
                    name,
                    generic_parameters,
                    target,
                    ..
                } => {
                    let name = source_type_path(module, name);
                    self.types.insert(name.clone());
                    self.aliases.insert(
                        name,
                        Alias {
                            bounds: generic_parameters
                                .iter()
                                .map(|parameter| (parameter.name.clone(), parameter.bounds.clone()))
                                .collect(),
                            parameters: generic_parameters
                                .iter()
                                .map(|parameter| parameter.name.clone())
                                .collect(),
                            target: target.clone(),
                            module: module.to_vec(),
                        },
                    );
                }
                Stmt::Use {
                    imports,
                    visibility,
                    ..
                } => {
                    for import in imports {
                        if !visibility.is_public()
                            && let Some(binding) = import.binding_name()
                        {
                            self.private_paths.insert(
                                crate::exports::join_path(&namespace, binding),
                                self.packages
                                    .binding(visibility, module, import.span.source),
                            );
                        }
                        let origin_package = module
                            .is_empty()
                            .then(|| {
                                self.packages
                                    .package_for_source(import.span.source)
                                    .map(str::to_owned)
                            })
                            .flatten();
                        let path = if let Some(pkg) = &origin_package {
                            if import.path.first().map(String::as_str) == Some("crate")
                                || import.path.first().map(String::as_str) == Some("self")
                            {
                                let mut rewritten = vec![pkg.clone()];
                                rewritten.extend(import.path.iter().skip(1).cloned());
                                rewritten.join("::")
                            } else {
                                import.path.join("::")
                            }
                        } else {
                            import.path.join("::")
                        };
                        match import.kind {
                            UseImportKind::Single => {
                                self.imports.entry(namespace.clone()).or_default().push((
                                    import.binding_name().expect("single import").to_owned(),
                                    path,
                                    origin_package,
                                ))
                            }
                            UseImportKind::Glob => self
                                .globs
                                .entry(namespace.clone())
                                .or_default()
                                .push((path, origin_package)),
                        }
                    }
                }
                Stmt::Module {
                    name,
                    statements: Some(children),
                    ..
                } => {
                    let mut child = module.to_vec();
                    child.push(name.clone());
                    self.collect(children, &child);
                }
                _ => {}
            }
        }
    }

    pub fn resolve(&self, ty: &Type, module: &[String]) -> Type {
        self.expand(ty, module, &mut HashSet::new())
    }

    /// Normalize an already resolved type without rebinding canonical names in
    /// the consumer's lexical module. Generic substitutions retain their identity.
    pub fn resolve_canonical(&self, ty: &Type) -> Type {
        self.expand_canonical(ty, &mut HashSet::new())
    }

    pub(crate) fn display(&self, ty: &Type) -> String {
        self.display_text(&ty.to_string())
    }

    pub(crate) fn display_text(&self, text: &str) -> String {
        let mut output = String::new();
        let mut name = String::new();
        let flush = |name: &mut String, output: &mut String| {
            output.push_str(self.display_name(name));
            name.clear();
        };
        for ch in text.chars() {
            if ch.is_alphanumeric() || matches!(ch, '_' | ':') {
                name.push(ch);
            } else {
                flush(&mut name, &mut output);
                output.push(ch);
            }
        }
        flush(&mut name, &mut output);
        output
    }

    pub(crate) fn display_name<'a>(&self, name: &'a str) -> &'a str {
        if self.types.contains(name) && !self.host_types.contains(name) {
            name.rsplit("::").next().unwrap_or(name)
        } else {
            name
        }
    }

    fn path(
        &self,
        name: &str,
        module: &[String],
        visiting: &mut HashSet<String>,
    ) -> Option<String> {
        self.declaration_path(name, module, visiting, DeclarationNamespace::Type)
    }

    fn declaration_path(
        &self,
        name: &str,
        module: &[String],
        visiting: &mut HashSet<String>,
        namespace: DeclarationNamespace,
    ) -> Option<String> {
        let pkg_root = self.packages.package_root(module);
        if namespace != DeclarationNamespace::Function
            && pkg_root.is_empty()
            && name.starts_with("crate::")
            && !name
                .strip_prefix("crate::")
                .and_then(|rest| rest.split("::").next())
                .is_some_and(|dep| self.packages.is_dependency(dep))
            && self.types.contains(name)
        {
            return Some(name.to_owned());
        }
        let segments = name.split("::").map(str::to_owned).collect::<Vec<_>>();
        let candidates =
            crate::exports::module_candidates_in_package(&self.packages, module, &segments);
        let anchored = matches!(
            segments.first().map(String::as_str),
            Some("crate" | "self" | "super")
        );
        for candidate in candidates.iter().take(1) {
            if namespace != DeclarationNamespace::Function
                && let Some(canonical) = self.exposed_types.get(candidate)
            {
                return Some(canonical.clone());
            }
            if match namespace {
                DeclarationNamespace::Function => self.functions.contains_key(candidate),
                DeclarationNamespace::Type => self.types.contains(candidate),
                DeclarationNamespace::Symbol => self.symbols.contains_key(candidate),
            } {
                return Some(candidate.clone());
            }
        }
        if anchored {
            return None;
        }
        let key = format!("{}|{name}", module.join("::"));
        if !visiting.insert(key.clone()) {
            return None;
        }
        let mut candidates = HashSet::new();
        if let Some(imports) = self.imports.get(&module.join("::")) {
            for (binding, target, origin_package) in imports {
                if segments.first() == Some(binding) {
                    let import_key = format!("import:{}:{binding}", module.join("::"));
                    if !visiting.insert(import_key.clone()) {
                        continue;
                    }
                    let suffix = segments
                        .iter()
                        .skip(1)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join("::");
                    let target = if suffix.is_empty() {
                        target.clone()
                    } else {
                        format!("{target}::{suffix}")
                    };
                    let origin_module = origin_package.as_deref().map(|pkg| vec![pkg.to_owned()]);
                    let lookup_module = origin_module.as_deref().unwrap_or(module);
                    if let Some(path) =
                        self.declaration_path(&target, lookup_module, visiting, namespace)
                    {
                        candidates.insert(path);
                    }
                    visiting.remove(&import_key);
                }
            }
        }
        if candidates.is_empty()
            && segments.len() == 1
            && let Some(globs) = self.globs.get(&module.join("::"))
        {
            for (glob, origin_package) in globs {
                let origin_module = origin_package.as_deref().map(|pkg| vec![pkg.to_owned()]);
                let lookup_module = origin_module.as_deref().unwrap_or(module);
                if let Some(path) = self.declaration_path(
                    &format!("{glob}::{name}"),
                    lookup_module,
                    visiting,
                    namespace,
                ) {
                    candidates.insert(path);
                }
            }
        }
        visiting.remove(&key);
        if candidates.len() == 1 {
            return candidates.into_iter().next();
        }
        if candidates.is_empty()
            && module.len() > pkg_root.len()
            && !matches!(
                segments.first().map(String::as_str),
                Some("crate" | "self" | "super")
            )
        {
            return self.declaration_path(name, &module[..module.len() - 1], visiting, namespace);
        }
        if candidates.is_empty() && !pkg_root.is_empty() {
            let can_access_first = segments
                .first()
                .is_some_and(|first| self.packages.can_access_root_package(pkg_root, first));
            if namespace != DeclarationNamespace::Function
                && can_access_first
                && let Some(canonical) = self.exposed_types.get(name)
            {
                return Some(canonical.clone());
            }
            if can_access_first
                && match namespace {
                    DeclarationNamespace::Function => self.functions.contains_key(name),
                    DeclarationNamespace::Type => self.types.contains(name),
                    DeclarationNamespace::Symbol => self.symbols.contains_key(name),
                }
            {
                return Some(name.to_owned());
            }
            if can_access_first
                && segments.first() != pkg_root.first()
                && segments
                    .first()
                    .is_some_and(|first| self.packages.is_dependency(first))
                && let Some(resolved) = self.declaration_path(name, &[], visiting, namespace)
            {
                return Some(resolved);
            }
            if namespace == DeclarationNamespace::Type && self.host_types.contains(name) {
                return Some(name.to_owned());
            }
            if namespace == DeclarationNamespace::Function
                && self.external_symbols.get(name) == Some(&crate::analysis::SymbolKind::Function)
            {
                return Some(name.to_owned());
            }
        }
        if candidates.is_empty() && namespace == DeclarationNamespace::Type {
            crate::standard_library::builtin_type_name(name)
                .or_else(|| crate::standard_library::builtin_trait_name(name))
                .map(str::to_owned)
        } else if candidates.is_empty() && namespace == DeclarationNamespace::Function {
            rils_builtins::builtin_function(name).map(|declaration| declaration.path.to_owned())
        } else {
            None
        }
    }
}
