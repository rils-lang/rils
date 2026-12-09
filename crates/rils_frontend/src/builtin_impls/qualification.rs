//! Preserve declaration scope when a body is copied into a consuming module.
use super::*;

pub(super) fn qualify(implementation: &mut BuiltinImpl) {
    let module = implementation.module.join("::");
    let transform = |ty: &Type| qualify_type(ty, &module);
    implementation.target = qualify_type(&implementation.target, &module);
    implementation.trait_type = implementation.trait_type.as_ref().map(transform);
    for parameter in &mut implementation.generic_parameters {
        parameter.bounds = parameter.bounds.iter().map(transform).collect();
        parameter.default = parameter.default.as_ref().map(transform);
    }
    for associated in &mut implementation.associated_types {
        associated.value = associated.value.as_ref().map(transform);
    }
    for method in &mut implementation.methods {
        for parameter in &mut method.parameters {
            parameter.type_annotation = parameter.type_annotation.as_ref().map(transform);
        }
        method.return_type = method.return_type.as_ref().map(transform);
        for parameter in &mut method.generic_parameters {
            parameter.bounds = parameter.bounds.iter().map(transform).collect();
            parameter.default = parameter.default.as_ref().map(transform);
        }
    }
}

fn qualify_name(name: &str, module: &str) -> String {
    if !name.contains("::") && rils_builtins::builtin_module_members(module).contains(&name) {
        format!("{module}::{name}")
    } else {
        name.into()
    }
}

fn qualify_type(ty: &Type, module: &str) -> Type {
    let one = |ty: &Type| Box::new(qualify_type(ty, module));
    let many = |types: &[Type]| types.iter().map(|ty| qualify_type(ty, module)).collect();
    match ty {
        Type::Named { name, arguments } => Type::Named {
            name: qualify_name(name, module),
            arguments: many(arguments),
        },
        Type::ConstrainedTrait {
            name,
            arguments,
            bindings,
        } => Type::ConstrainedTrait {
            name: qualify_name(name, module),
            arguments: many(arguments),
            bindings: bindings
                .iter()
                .map(|(item, ty)| (item.clone(), qualify_type(ty, module)))
                .collect(),
        },
        Type::BoundVariable { name, bounds } => Type::BoundVariable {
            name: name.clone(),
            bounds: many(bounds),
        },
        Type::Associated {
            base,
            trait_name,
            trait_arguments,
            name,
            arguments,
        } => Type::Associated {
            base: one(base),
            trait_name: trait_name.as_ref().map(|name| qualify_name(name, module)),
            trait_arguments: many(trait_arguments),
            name: name.clone(),
            arguments: many(arguments),
        },
        Type::Reference { mutable, inner } => Type::Reference {
            mutable: *mutable,
            inner: one(inner),
        },
        Type::Tuple(types) => Type::Tuple(many(types)),
        Type::Option(inner) => Type::Option(one(inner)),
        Type::Result(ok, error) => Type::Result(one(ok), one(error)),
        Type::Array { element, length } => Type::Array {
            element: one(element),
            length: *length,
        },
        Type::ArrayParameter { element, length } => Type::ArrayParameter {
            element: one(element),
            length: length.clone(),
        },
        Type::Slice(element) => Type::Slice(one(element)),
        Type::Function {
            parameters,
            return_type,
        } => Type::Function {
            parameters: parameters.as_ref().map(|parameters| many(parameters)),
            return_type: one(return_type),
        },
        _ => ty.clone(),
    }
}
