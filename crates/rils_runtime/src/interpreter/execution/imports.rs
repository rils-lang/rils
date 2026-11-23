//! Modules export bindings; enums export their declared variant constructors.
use super::*;
use crate::value::{Binding, Declaration};

pub(super) fn same_binding(left: &Binding, right: &Binding) -> bool {
    match (left, right) {
        (Binding::Value(left), Binding::Value(right)) => left
            .callable()
            .zip(right.callable())
            .is_some_and(|(left, right)| left.same_target(&right)),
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
    environment: &EnvironmentRef,
    span: Span,
) -> Result<Vec<(String, Binding)>, RuntimeError> {
    let mut values = match value {
        Binding::Declaration(Declaration::Module(module)) => module
            .public
            .borrow()
            .iter()
            .map(|name| {
                module
                    .members
                    .borrow()
                    .binding(name)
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
        module_scope: bool,
    ) -> Result<Flow, RuntimeError> {
        for import in imports {
            if import.kind == crate::ast::UseImportKind::Glob {
                let value = resolve(import, environment, module_scope)?;
                let values = exports(value, environment, import.span)?;
                if let Some((name, _)) = values.iter().find(|(name, value)| {
                    let scope = environment.borrow();
                    scope.contains_local(name)
                        && !scope
                            .binding(name)
                            .is_some_and(|existing| same_binding(&existing, value))
                }) {
                    return Err(RuntimeError::new(
                        format!("name `{name}` is already defined"),
                        import.span,
                    ));
                }
                for (name, value) in values {
                    if environment.borrow().contains_local(&name) {
                        continue;
                    }
                    environment.borrow_mut().define(name, value, false, None);
                }
                continue;
            }
            let value = resolve(import, environment, module_scope)?;
            let name = import.binding_name().expect("single import").to_owned();
            if environment.borrow().contains_local(&name) {
                return Err(RuntimeError::new(
                    format!("name `{name}` is already defined"),
                    import.span,
                ));
            }
            environment.borrow_mut().define(name, value, false, None);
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
