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
mod defaults;
mod derived_fields;
mod functions;
mod impl_matching;
mod incremental;
mod inheritance;
mod layout_contract;

mod members;
mod obligations;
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
    imports: HashMap<String, Vec<(String, String)>>,
    globs: HashMap<String, Vec<String>>,
    private_paths: HashMap<String, Vec<String>>,
    functions: HashMap<String, crate::Span>,
    function_definitions: HashMap<crate::Span, GenericFunctionDeclaration>,
    traits: HashMap<String, traits::TraitDeclaration>,
    implementations: Vec<obligations::ImplementationDeclaration>,
    inherent_methods: Vec<receivers::InherentImplementation>,
    fields: HashMap<String, HashSet<String>>,
    host_types: HashSet<String>,
    host_flags: HashSet<String>,
    symbols: HashMap<String, (crate::Span, crate::analysis::SymbolKind)>,
    external_symbols: HashMap<String, crate::analysis::SymbolKind>,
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
        self.types.insert(name.to_owned());
        if copy {
            self.host_types.insert(name.to_owned());
        }
    }
    /// Host nominal types use the same canonical identities as source types.
    pub fn extend_host_contract(&mut self, host: &rils_host::HostContract) {
        self.host_types
            .extend(host.types().map(|declaration| declaration.name.clone()));
        self.host_flags.extend(
            host.types()
                .filter(|declaration| {
                    declaration
                        .enum_definition
                        .as_ref()
                        .is_some_and(|definition| definition.flags)
                })
                .map(|declaration| declaration.name.clone()),
        );
        self.types
            .extend(host.types().map(|declaration| declaration.name.clone()));
    }

    /// Whether a canonical path denotes a source type declaration.
    pub fn is_declared_type(&self, name: &str) -> bool {
        self.types.contains(name) || self.exposed_types.contains_key(name)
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

    pub(crate) fn extend_exports(&mut self, exports: &crate::exports::ExportTable) {
        let bindings = std::sync::Arc::make_mut(&mut self.exports);
        for (module, entries) in exports {
            let destination = bindings.entry(module.clone()).or_default();
            for entry in entries {
                if let Some(existing) = destination.iter_mut().find(|existing| {
                    existing.name == entry.name
                        && existing.canonical_path == entry.canonical_path
                        && existing.visibility == entry.visibility
                }) {
                    *existing = entry.clone();
                } else {
                    destination.push(entry.clone());
                }
            }
        }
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
                    self.types.insert(canonical);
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
                    self.exposed_types.insert(path, canonical.into());
                } else {
                    self.exposed_types.remove(&path);
                }
            }
        }
    }

    pub fn from_programs<'a>(
        programs: impl IntoIterator<Item = (&'a [String], &'a Program)>,
    ) -> Self {
        let mut result = Self::default();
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
            crate::exports::collect_exports(program, module, None, &mut exports);
        }
        crate::exports::resolve_reexports(&mut exports, programs.iter().copied());
        result.extend_exports(&exports);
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
                    crate::exports::join_path(&namespace, name),
                    defaults::TypeParameters {
                        parameters: generic_parameters.clone(),
                        module: module.to_vec(),
                    },
                );
            }
            if statement
                .visibility()
                .is_some_and(|visibility| !visibility.is_public())
            {
                let name = match statement {
                    Stmt::Struct { name, .. }
                    | Stmt::Enum { name, .. }
                    | Stmt::Trait { name, .. }
                    | Stmt::TypeAlias { name, .. }
                    | Stmt::Function { name, .. }
                    | Stmt::Module { name, .. } => Some(name),
                    _ => None,
                };
                if let Some(name) = name {
                    self.private_paths
                        .insert(crate::exports::join_path(&namespace, name), module.to_vec());
                }
            }
            match statement {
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
                                        SourceMethodId::new(*span, trait_name, &method.name),
                                    )
                                })
                                .collect(),
                            field_traits: derived_fields::for_implementation(
                                statements, target, trait_name, *span,
                            ),
                            derived: derived_fields::is_derived(
                                statements, target, trait_name, *span,
                            ),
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
                    let name = crate::exports::join_path(&namespace, name);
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
                    methods,
                    ..
                } => {
                    self.inherent_methods
                        .push(receivers::InherentImplementation {
                            target: target.clone(),
                            methods: methods
                                .iter()
                                .map(|method| {
                                    (
                                        method.name.clone(),
                                        receivers::source_receiver(&method.parameters),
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
                Stmt::Struct { name, fields, .. } => {
                    let name = crate::exports::join_path(&namespace, name);
                    self.types.insert(name.clone());
                    self.fields.insert(
                        name,
                        fields.iter().map(|field| field.name.clone()).collect(),
                    );
                }
                Stmt::Enum { name, .. } => {
                    self.types
                        .insert(crate::exports::join_path(&namespace, name));
                }
                Stmt::TypeAlias {
                    name,
                    generic_parameters,
                    target,
                    ..
                } => {
                    let name = crate::exports::join_path(&namespace, name);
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
                                module.to_vec(),
                            );
                        }
                        let path = import.path.join("::");
                        match import.kind {
                            UseImportKind::Single => {
                                self.imports.entry(namespace.clone()).or_default().push((
                                    import.binding_name().expect("single import").to_owned(),
                                    path,
                                ))
                            }
                            UseImportKind::Glob => {
                                self.globs.entry(namespace.clone()).or_default().push(path)
                            }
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
        self.resolve(ty, &[])
    }

    pub(crate) fn display(&self, ty: &Type) -> String {
        self.display_text(&ty.to_string())
    }

    pub(crate) fn display_text(&self, text: &str) -> String {
        let mut output = String::new();
        let mut name = String::new();
        let flush = |name: &mut String, output: &mut String| {
            if self.types.contains(name) && !self.host_types.contains(name) {
                output.push_str(name.rsplit("::").next().unwrap_or(name));
            } else {
                output.push_str(name);
            }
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
        let segments = name.split("::").map(str::to_owned).collect::<Vec<_>>();
        let candidates = crate::exports::module_candidates(module, &segments);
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
            for (binding, target) in imports {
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
                    if let Some(path) = self.declaration_path(&target, module, visiting, namespace)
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
            for glob in globs {
                if let Some(path) =
                    self.declaration_path(&format!("{glob}::{name}"), module, visiting, namespace)
                {
                    candidates.insert(path);
                }
            }
        }
        visiting.remove(&key);
        if candidates.len() == 1 {
            return candidates.into_iter().next();
        }
        if candidates.is_empty()
            && !module.is_empty()
            && !matches!(
                segments.first().map(String::as_str),
                Some("crate" | "self" | "super")
            )
        {
            return self.declaration_path(name, &module[..module.len() - 1], visiting, namespace);
        }
        if candidates.is_empty() && namespace == DeclarationNamespace::Type {
            crate::standard_library::builtin_type_name(name)
                .or_else(|| crate::standard_library::builtin_trait_name(name))
                .map(|builtin| {
                    if name.contains("::") && self.types.contains(builtin) {
                        name.to_owned()
                    } else {
                        builtin.to_owned()
                    }
                })
        } else if candidates.is_empty() && namespace == DeclarationNamespace::Function {
            rils_builtins::builtin_function(name).map(|declaration| declaration.path.to_owned())
        } else {
            None
        }
    }

    fn expand(&self, ty: &Type, module: &[String], visiting: &mut HashSet<String>) -> Type {
        let child =
            |ty: &Type, visiting: &mut HashSet<String>| Box::new(self.expand(ty, module, visiting));
        let children = |types: &[Type], visiting: &mut HashSet<String>| {
            types
                .iter()
                .map(|ty| self.expand(ty, module, visiting))
                .collect()
        };
        match ty {
            Type::Named { name, arguments } => {
                let arguments: Vec<Type> = children(arguments, visiting);
                if self.path(name, module, &mut HashSet::new()).is_none()
                    && let Some((owner, member)) = name.rsplit_once("::")
                {
                    let base = self.expand(&Type::named(owner), module, visiting);
                    if matches!(&base, Type::Named { name, .. } if self.is_declared_type(name)) {
                        return self.expand(
                            &Type::Associated {
                                base: Box::new(base),
                                trait_name: None,
                                trait_arguments: Vec::new(),
                                name: member.to_owned(),
                                arguments,
                            },
                            module,
                            visiting,
                        );
                    }
                }
                let name = self
                    .path(name, module, &mut HashSet::new())
                    .unwrap_or_else(|| name.clone());
                let arguments = if self.type_parameters.contains_key(&name)
                    && !self.traits.contains_key(&name)
                {
                    self.complete_type_arguments(&name, arguments, None, visiting)
                } else {
                    arguments
                };
                if let Some(alias) = self.aliases.get(&name)
                    && alias.parameters.len() == arguments.len()
                    && visiting.insert(name.clone())
                {
                    // Resolve the alias body at its declaration before substituting
                    // caller arguments, which already carry their own identities.
                    let target = self.qualify_projections_inner(
                        &alias.target,
                        &alias.bounds,
                        &alias.module,
                        visiting,
                    );
                    let target = self.expand(&target, &alias.module, visiting);
                    let substitutions = alias.parameters.iter().cloned().zip(arguments).collect();
                    let result = self.expand(&target.substitute(&substitutions), &[], visiting);
                    visiting.remove(&name);
                    return result;
                }
                if !self.is_declared_type(&name)
                    && let Some(primitive) = crate::standard_library::builtin_type_name(&name)
                        .and_then(|name| Type::from_builtin_name(name, &arguments))
                {
                    return primitive;
                }
                Type::Named { name, arguments }
            }
            Type::Option(item) => Type::Option(child(item, visiting)),
            Type::Result(ok, error) => Type::Result(child(ok, visiting), child(error, visiting)),
            Type::Tuple(items) => Type::Tuple(children(items, visiting)),
            Type::Slice(item) => Type::Slice(child(item, visiting)),
            Type::Array { element, length } => Type::Array {
                element: child(element, visiting),
                length: *length,
            },
            Type::ArrayParameter { element, length } => Type::ArrayParameter {
                element: child(element, visiting),
                length: length.clone(),
            },
            Type::Reference { mutable, inner } => Type::Reference {
                mutable: *mutable,
                inner: child(inner, visiting),
            },
            Type::Function {
                parameters,
                return_type,
            } => Type::Function {
                parameters: parameters.as_ref().map(|types| children(types, visiting)),
                return_type: child(return_type, visiting),
            },
            Type::Associated {
                base,
                trait_name,
                trait_arguments,
                name,
                arguments,
            } => {
                let base = self.expand(base, module, visiting);
                let arguments = children(arguments, visiting);
                let trait_arguments = children(trait_arguments, visiting);
                let trait_name = trait_name.as_ref().map(|name| {
                    self.path(name, module, &mut HashSet::new())
                        .unwrap_or_else(|| name.clone())
                });
                let projection = Type::Associated {
                    base: Box::new(base.clone()),
                    trait_name: trait_name.clone(),
                    trait_arguments: trait_arguments.clone(),
                    name: name.clone(),
                    arguments: arguments.clone(),
                };
                let key = format!("projection:{projection}");
                if visiting.insert(key.clone()) {
                    let owner = trait_name.as_ref().map(|name| {
                        let required = Type::Named {
                            name: name.clone(),
                            arguments: trait_arguments.clone(),
                        };
                        self.trait_instance(&base, &required).unwrap_or(required)
                    });
                    let resolved =
                        self.projection(&base, owner.as_ref(), name, &arguments, visiting);
                    if let Some(resolved) = resolved {
                        let result = self.expand(&resolved, &[], visiting);
                        visiting.remove(&key);
                        return result;
                    }
                    visiting.remove(&key);
                }
                projection
            }
            Type::BoundVariable { name, bounds } => Type::BoundVariable {
                name: name.clone(),
                bounds: children(bounds, visiting),
            },
            _ => ty.clone(),
        }
    }
}
