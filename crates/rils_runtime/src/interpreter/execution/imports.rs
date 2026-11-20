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
