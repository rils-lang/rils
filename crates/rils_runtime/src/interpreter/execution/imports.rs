//! Modules export bindings; enums export their declared variant constructors.
use super::*;
use crate::value::{Binding, Declaration};
use rils_frontend::analysis::{ExternalFunction, ImportedDeclaration, ModuleImports, SymbolKind};

pub(super) type LinkedImports = HashMap<Span, HashSet<String>>;

/// Fetch the declaration selected by the frontend in its original scope. In particular,
/// a re-export does not require executing either intermediate module.
fn declared_binding(
    entry: &ImportedDeclaration,
    environment: &EnvironmentRef,
    span: Span,
) -> Option<Binding> {
    if let Some(ExternalFunction::Builtin(path)) = &entry.external_function {
        return Environment::global_root(environment).borrow().binding(path);
    }
    match entry.kind {
        SymbolKind::Type | SymbolKind::Trait => environment
            .borrow()
            .canonical_declaration(&entry.canonical_path)
            .map(Binding::Declaration),
        SymbolKind::Variant => {
            let (owner, name) = entry.canonical_path.rsplit_once("::")?;
            let Declaration::EnumType(definition) =
                environment.borrow().canonical_declaration(owner)?
            else {
                return None;
            };
            let module = owner.rsplit_once("::").map_or("", |(module, _)| module);
            let path = module
                .split("::")
                .filter(|p| !p.is_empty())
                .map(str::to_owned)
                .collect::<Vec<_>>();
            let scope = Environment::resolve_module_environment(environment, &path)?;
            Some(
                Value::from_callable(Rc::new(VariantConstructor {
                    type_definition: definition,
                    variant: name.into(),
                    environment: scope,
                }))
                .into(),
            )
        }
        SymbolKind::Function | SymbolKind::Module => {
            let path: Vec<_> = entry
                .canonical_path
                .split("::")
                .map(str::to_owned)
                .collect();
            let (name, owner) = path.split_last()?;
            if let Some(value) = Environment::resolve_module_environment(environment, owner)
                .and_then(|scope| scope.borrow().local_binding(name))
            {
                return Some(value);
            }
            // Standard modules are inherited by the script root from its prelude.
            if entry.kind == SymbolKind::Module {
                return resolve_visible_path(&path, &Environment::global_root(environment), span)
                    .ok();
            }
            None
        }
        _ => None,
    }
}

pub(super) fn link(
    import: &crate::ast::UseImport,
    environment: &EnvironmentRef,
    resolved: &ModuleImports,
    linked: &mut LinkedImports,
) -> Result<Vec<String>, RuntimeError> {
    let mut data_slots = HashMap::new();
    for entry in resolved
        .get(&import.span)
        .into_iter()
        .flatten()
        .filter(|entry| entry.kind == SymbolKind::Variable)
    {
        let path = entry
            .canonical_path
            .split("::")
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let (name, owner) = path.split_last().unwrap();
        let slot = Environment::resolve_module_environment(environment, owner)
            .and_then(|scope| scope.borrow().slot(name))
            .ok_or_else(|| RuntimeError::new("missing imported data", import.span))?;
        let scope = environment.borrow();
        let existing = data_slots.get(&entry.name).cloned().or_else(|| {
            scope
                .contains_local(&entry.name)
                .then(|| scope.slot(&entry.name))
                .flatten()
        });
        if (scope.contains_local(&entry.name) || existing.is_some())
            && !(import.kind == crate::ast::UseImportKind::Glob
                && existing.is_some_and(|old| Rc::ptr_eq(&old, &slot)))
        {
            return Err(RuntimeError::new(
                format!("name `{}` is already defined", entry.name),
                import.span,
            ));
        }
        data_slots.insert(entry.name.clone(), slot);
    }
    let bindings = resolved
        .get(&import.span)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            declared_binding(entry, environment, import.span)
                .map(|value| (entry.name.clone(), value))
        })
        .collect::<Vec<_>>();
    let mut names = bindings
        .iter()
        .map(|(name, _)| name.clone())
        .collect::<Vec<_>>();
    if let Some(name) = names.iter().find(|name| data_slots.contains_key(*name)) {
        return Err(RuntimeError::new(
            format!("name `{name}` is already defined"),
            import.span,
        ));
    }
    names.extend(data_slots.keys().cloned());
    bind_all(bindings, environment, import)?;
    for (name, slot) in data_slots {
        environment.borrow_mut().define_slot(name, slot);
    }

    if !names.is_empty() {
        linked
            .entry(import.span)
            .or_default()
            .extend(names.iter().cloned());
    }
    Ok(names)
}

fn bind_all(
    bindings: Vec<(String, Binding)>,
    environment: &EnvironmentRef,
    import: &crate::ast::UseImport,
) -> Result<(), RuntimeError> {
    // Check the whole import before publishing any of its bindings to a persistent Engine.
    let mut additions = HashMap::new();
    let mut scope = environment.borrow_mut();
    for (name, value) in bindings {
        if scope.contains_local(&name) || additions.contains_key(&name) {
            let existing = additions
                .get(&name)
                .cloned()
                .or_else(|| scope.binding(&name));
            if import.kind == crate::ast::UseImportKind::Glob
                && existing.is_some_and(|old| same_binding(&old, &value))
            {
                continue;
            }
            return Err(RuntimeError::new(
                format!("name `{name}` is already defined"),
                import.span,
            ));
        }
        additions.insert(name, value);
    }
    for (name, value) in additions {
        scope.define(name, value, false, None);
    }
    Ok(())
}

pub(super) fn same_binding(left: &Binding, right: &Binding) -> bool {
    match (left, right) {
        (Binding::Value(left), Binding::Value(right)) => left
            .callable()
            .zip(right.callable())
            .is_some_and(|(left, right)| {
                left.same_target(&right)
                    || left
                        .downcast::<VariantConstructor>()
                        .zip(right.downcast::<VariantConstructor>())
                        .is_some_and(|(a, b)| {
                            Rc::ptr_eq(&a.type_definition, &b.type_definition)
                                && a.variant == b.variant
                        })
            }),
        (Binding::Declaration(left), Binding::Declaration(right)) => match (left, right) {
            (Declaration::BuiltinType(left), Declaration::BuiltinType(right)) => left == right,
            (Declaration::StructType(left), Declaration::StructType(right)) => {
                Rc::ptr_eq(left, right)
            }
            (Declaration::EnumType(left), Declaration::EnumType(right)) => Rc::ptr_eq(left, right),
            (Declaration::TraitType(left), Declaration::TraitType(right)) => {
                Rc::ptr_eq(left, right)
            }
            (Declaration::TypeAlias(left), Declaration::TypeAlias(right)) => {
                Rc::ptr_eq(left, right)
            }
            (Declaration::HostType(left), Declaration::HostType(right)) => Rc::ptr_eq(left, right),
            (Declaration::Module(left), Declaration::Module(right)) => Rc::ptr_eq(left, right),
            _ => false,
        },
        _ => false,
    }
}

pub(super) fn exports(
    value: Binding,
    include_scoped: bool,
    environment: &EnvironmentRef,
    span: Span,
) -> Result<Vec<(String, Binding)>, RuntimeError> {
    let mut values = match value {
        Binding::Declaration(Declaration::Module(module)) => module
            .public
            .borrow()
            .iter()
            .cloned()
            .chain(
                include_scoped
                    .then(|| {
                        module
                            .members
                            .borrow()
                            .scoped_member_names(&environment.borrow())
                    })
                    .into_iter()
                    .flatten(),
            )
            .map(|name| {
                module
                    .members
                    .borrow()
                    .local_binding(&name)
                    .map(|value| (name.clone(), value))
                    .ok_or_else(|| {
                        RuntimeError::new(format!("module export `{name}` is unavailable"), span)
                    })
            })
            .collect::<Result<Vec<_>, _>>()?,
        Binding::Declaration(Declaration::EnumType(definition)) => definition
            .variants
            .iter()
            .map(|variant| {
                let name = enum_variant_name(variant).to_owned();
                let value = Value::from_callable(Rc::new(VariantConstructor {
                    type_definition: definition.clone(),
                    variant: name.clone(),
                    environment: environment.clone(),
                }));
                (name, value.into())
            })
            .collect(),
        _ => {
            return Err(RuntimeError::new(
                "glob import target must be a module or enum",
                span,
            ));
        }
    };
    values.sort_by(|left, right| left.0.cmp(&right.0));
    Ok(values)
}

impl Interpreter {
    pub(super) fn execute_imports(
        &self,
        imports: &[crate::ast::UseImport],
        environment: &EnvironmentRef,
        linked: Option<&LinkedImports>,
    ) -> Result<Flow, RuntimeError> {
        for import in imports {
            let prepared = linked.and_then(|items| items.get(&import.span));
            if import
                .binding_name()
                .is_some_and(|name| prepared.is_some_and(|names| names.contains(name)))
            {
                continue;
            }
            if import.kind == crate::ast::UseImportKind::Glob {
                let value = resolve(import, environment, linked.is_some())?;
                let values = exports(value, true, environment, import.span)?
                    .into_iter()
                    .filter(|(name, _)| !prepared.is_some_and(|names| names.contains(name)))
                    .collect();
                bind_all(values, environment, import)?;
                continue;
            }
            let value = resolve(import, environment, linked.is_some())?;
            let name = import.binding_name().expect("single import").to_owned();
            bind_all(vec![(name, value)], environment, import)?;
        }
        Ok(Flow::Value(Value::from(
            rils_execution::value::native_unit(),
        )))
    }
}

pub(super) fn resolve(
    import: &crate::ast::UseImport,
    environment: &EnvironmentRef,
    module_scope: bool,
) -> Result<Binding, RuntimeError> {
    if module_scope && let Some(ty) = environment.borrow().imported_type(&import.path) {
        return Ok(ty.into());
    }
    resolve_visible_path(&import.path, environment, import.span)
}
