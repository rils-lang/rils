mod associated;
mod variants;
pub use variants::standard_variant_type;
mod instances;
pub use associated::builtin_associated_member_type;
pub use instances::{builtin_instance_supported, syntax_constructor, syntax_constructor_type};
mod declarations;
mod iterator_requirements;
mod requirements;
pub use iterator_requirements::{
    iterator_copied_or_cloned_item, iterator_item_type, iterator_native_method_error,
};
pub use requirements::builtin_method_requirements;
pub(crate) use requirements::method_contract;
mod defaults;
mod traits;
pub(crate) use declarations::associated_types as builtin_associated_types;
pub use declarations::{
    BuiltinEnumDeclaration, BuiltinStructDeclaration, builtin_enum_declarations,
    builtin_runtime_enum_declarations, builtin_runtime_struct_declarations,
    builtin_struct_declarations,
};
pub use defaults::{builtin_default_method_for_type, builtin_trait_default_candidates};
pub(crate) use traits::builtin_declares_trait;
pub use traits::builtin_implements_with;

use std::collections::HashMap;

use crate::types::{FunctionSignature, Type};

/// A declared native factory whose result type is supplied by the call site.
pub fn empty_native_self_factory_symbol(owner: &str, method: &str) -> Option<&'static str> {
    let declaration = builtin_named_declaration(owner)?;
    let member = declaration.member(method)?;
    (matches!(
        declaration.kind,
        rils_builtins::BuiltinKind::Primitive
            | rils_builtins::BuiltinKind::Struct
            | rils_builtins::BuiltinKind::Enum
    ) && member.receiver.is_none()
        && member.signature.is_some_and(|signature| {
            !signature.variadic
                && signature.parameters.is_empty()
                && signature.result == rils_builtins::TypePattern::SelfType
        }))
    .then_some(member.native_symbol)
    .flatten()
}

/// Check a factory result against its declaration, retaining checked generic
/// parameters while rejecting incomplete inference and unrelated owner types.
pub fn empty_native_self_factory_result_matches(symbol: &str, result: &Type) -> bool {
    let Some((owner, member)) = rils_builtins::native_member_owner(symbol) else {
        return false;
    };
    if empty_native_self_factory_symbol(owner.path, member.name) != Some(symbol)
        || !result.is_type_witness()
    {
        return false;
    }
    builtin_type_arguments(result).is_some_and(|(result_owner, arguments)| {
        std::ptr::eq(owner, result_owner) && arguments.len() == owner.type_parameters.len()
    })
}

/// A declared zero-argument native `new` factory.
pub fn empty_native_constructor_symbol(owner: &str) -> Option<&'static str> {
    empty_native_self_factory_symbol(owner, "new")
}

pub fn standard_function_signature(name: &str) -> Option<FunctionSignature> {
    if let Some(declaration) = rils_builtins::builtin_function(name) {
        let signature = declaration
            .signature
            .expect("function declaration has a signature");
        let return_type = resolve_type_pattern(signature.result);
        return Some(if signature.variadic {
            FunctionSignature::variadic(return_type)
        } else {
            FunctionSignature::fixed(
                signature
                    .parameters
                    .iter()
                    .copied()
                    .map(resolve_type_pattern)
                    .collect(),
                return_type,
            )
        });
    }
    None
}

/// Returns the runtime ABI view of a standard function signature, replacing
/// declaration generics with type-erased slots while preserving its shape.
pub fn erased_standard_function_signature(name: &str) -> Option<FunctionSignature> {
    let signature = standard_function_signature(name)?;
    Some(FunctionSignature {
        parameters: signature
            .parameters
            .map(|parameters| parameters.into_iter().map(erase_type_variables).collect()),
        return_type: erase_type_variables(signature.return_type),
    })
}

fn erase_type_variables(ty: Type) -> Type {
    match ty {
        Type::Variable(_) => Type::Unknown,
        Type::Tuple(elements) => {
            Type::Tuple(elements.into_iter().map(erase_type_variables).collect())
        }
        Type::Array { element, length } => Type::Array {
            element: Box::new(erase_type_variables(*element)),
            length,
        },
        Type::ArrayParameter { element, length } => Type::ArrayParameter {
            element: Box::new(erase_type_variables(*element)),
            length,
        },
        Type::Slice(element) => Type::Slice(Box::new(erase_type_variables(*element))),
        Type::Reference { mutable, inner } => Type::Reference {
            mutable,
            inner: Box::new(erase_type_variables(*inner)),
        },
        Type::Function {
            parameters,
            return_type,
        } => Type::Function {
            parameters: parameters
                .map(|parameters| parameters.into_iter().map(erase_type_variables).collect()),
            return_type: Box::new(erase_type_variables(*return_type)),
        },
        Type::Option(inner) => Type::Option(Box::new(erase_type_variables(*inner))),
        Type::Result(ok, error) => Type::Result(
            Box::new(erase_type_variables(*ok)),
            Box::new(erase_type_variables(*error)),
        ),
        Type::Named { name, arguments } => Type::Named {
            name,
            arguments: arguments.into_iter().map(erase_type_variables).collect(),
        },
        Type::ConstrainedTrait {
            name,
            arguments,
            bindings,
        } => Type::ConstrainedTrait {
            name,
            arguments: arguments.into_iter().map(erase_type_variables).collect(),
            bindings: bindings
                .into_iter()
                .map(|(item, ty)| (item, erase_type_variables(ty)))
                .collect(),
        },
        Type::Associated { .. } => Type::Unknown,
        concrete => concrete,
    }
}

pub fn builtin_member_type(object: &Type, name: &str) -> Option<Type> {
    let (_, mut self_type, mut generics) = builtin_owner(object)?;
    let Some(member) = builtin_member_for_type(object, name) else {
        let trait_name = defaults::builtin_default_signature_owner(object, name)?;
        return builtin_trait_member_type(trait_name, object, name);
    };
    if matches!(self_type, Type::String) && rils_builtins::builtin_member("string", name).is_none()
    {
        self_type = Type::Str;
    }
    if member.kind == rils_builtins::BuiltinMemberKind::Constant {
        return None;
    }
    if member.kind == rils_builtins::BuiltinMemberKind::Field {
        return Some(resolve_member_pattern(
            member.value_type?,
            &self_type,
            &generics,
        ));
    }
    let signature = member.signature?;
    for parameter in member.type_parameters {
        generics.insert(parameter, Type::Variable((*parameter).into()));
    }
    Some(Type::function(
        signature
            .parameters
            .iter()
            .copied()
            .map(|pattern| resolve_member_pattern(pattern, &self_type, &generics))
            .collect(),
        resolve_member_pattern(signature.result, &self_type, &generics),
    ))
}

/// Resolves an exported associated type using its declaration's generic arguments.
pub fn builtin_associated_type(object: &Type, trait_name: &str, name: &str) -> Option<Type> {
    let trait_name = builtin_trait_name(trait_name).unwrap_or(trait_name);
    let (owner, self_type, generics) = builtin_owner(object)?;
    let declaration = rils_builtins::builtin(owner)?;
    let target =
        declarations::associated_types(declaration).get(&(trait_name.into(), name.into()))?;
    let mut substitutions = generics
        .into_iter()
        .map(|(name, ty)| (name.to_owned(), ty))
        .collect::<HashMap<_, _>>();
    substitutions.insert("Self".into(), self_type);
    Some(target.substitute(&substitutions))
}

pub fn builtin_iterator_item_type(object: &Type) -> Option<Type> {
    builtin_trait_member_for_type(object, "Iterator", "next")?;
    builtin_associated_type(object, "Iterator", "Item")
}

pub fn builtin_into_iterator_item_type(object: &Type) -> Option<Type> {
    builtin_trait_member_for_type(object, "IntoIterator", "into_iter")?;
    builtin_associated_type(object, "IntoIterator", "Item")
}

pub fn builtin_associated_function_signature(owner: &str, name: &str) -> Option<FunctionSignature> {
    let declaration = builtin_named_declaration(owner)?;
    let member = declaration.member(name)?;
    if member.kind != rils_builtins::BuiltinMemberKind::AssociatedFunction {
        return None;
    }
    let signature = member.signature?;
    let arguments = declaration
        .type_parameters
        .iter()
        .map(|name| Type::Variable((*name).into()))
        .collect::<Vec<_>>();
    let self_type =
        Type::from_builtin_name(declaration.path, &arguments).unwrap_or_else(|| Type::Named {
            name: declaration.path.into(),
            arguments,
        });
    let generics = declaration
        .type_parameters
        .iter()
        .map(|parameter| (*parameter, Type::Variable((*parameter).into())))
        .collect::<HashMap<_, _>>();
    Some(FunctionSignature::fixed(
        signature
            .parameters
            .iter()
            .copied()
            .map(|pattern| resolve_member_pattern(pattern, &self_type, &generics))
            .collect(),
        resolve_member_pattern(signature.result, &self_type, &generics),
    ))
}

pub fn builtin_trait_member_type(trait_name: &str, object: &Type, name: &str) -> Option<Type> {
    let trait_name = builtin_trait_name(trait_name).unwrap_or(trait_name);
    let (member, self_type, mut generics) =
        if let Some(member) = builtin_trait_member_for_type(object, trait_name, name) {
            let (_, self_type, generics) = builtin_owner(object)?;
            (member, self_type, generics)
        } else {
            (
                rils_builtins::builtin_member(trait_name, name)?,
                object.clone(),
                HashMap::new(),
            )
        };
    let signature = member.signature?;
    if let Some(declaration) = rils_builtins::builtin(trait_name) {
        for parameter in declaration.type_parameters {
            generics
                .entry(parameter)
                .or_insert_with(|| Type::Variable((*parameter).into()));
        }
    }
    for parameter in member.type_parameters {
        generics.insert(parameter, Type::Variable((*parameter).into()));
    }
    if trait_name == "Iterator"
        && matches!(name, "copied" | "cloned")
        && let Some(Type::Reference {
            mutable: false,
            inner,
        }) = builtin_iterator_item_type(&self_type)
    {
        generics.insert("T", *inner);
    }
    Some(Type::function(
        signature
            .parameters
            .iter()
            .copied()
            .map(|pattern| resolve_member_pattern(pattern, &self_type, &generics))
            .collect(),
        resolve_member_pattern(signature.result, &self_type, &generics),
    ))
}

pub fn builtin_receiver_mode(object: &Type, name: &str) -> Option<rils_builtins::ReceiverMode> {
    builtin_member_for_type(object, name)
        .or_else(|| {
            rils_builtins::builtin_member(
                defaults::builtin_default_signature_owner(object, name)?,
                name,
            )
        })?
        .receiver
}

/// Resolve native trait methods through their declared trait and an obligation
/// query. Structural types need not have a named built-in owner.
pub fn native_trait_method_candidates(
    name: &str,
    mut satisfies: impl FnMut(&str) -> bool,
) -> Vec<(String, &'static rils_builtins::BuiltinMember)> {
    rils_builtins::BUILTINS
        .iter()
        .filter(|declaration| declaration.kind == rils_builtins::BuiltinKind::Trait)
        .filter_map(|declaration| {
            let member = declaration.member(name)?;
            let (module, _) = rils_builtins::native_definitions::TRAIT_EXPORTS
                .iter()
                .find(|(_, name)| *name == declaration.path)?;
            let owner = format!("{module}::{}", declaration.path);
            (member.receiver.is_some() && member.native_symbol.is_some() && satisfies(&owner))
                .then_some((owner, member))
        })
        .collect()
}

pub fn builtin_member_for_type(
    object: &Type,
    name: &str,
) -> Option<&'static rils_builtins::BuiltinMember> {
    let (owner, _, _) = builtin_owner(object)?;
    let member = rils_builtins::builtin_member(owner, name).or_else(|| {
        (owner == "string")
            .then(|| {
                rils_builtins::builtin_member("str", name)
                    .filter(|member| member.receiver == Some(rils_builtins::ReceiverMode::Shared))
            })
            .flatten()
    })?;
    builtin_member_receiver_available(object, member).then_some(member)
}

pub fn builtin_trait_member_for_type(
    object: &Type,
    trait_name: &str,
    name: &str,
) -> Option<&'static rils_builtins::BuiltinMember> {
    let (owner, _, _) = builtin_owner(object)?;
    let member = rils_builtins::builtin(owner)?
        .members
        .iter()
        .find(|member| member.name == name && member.trait_name == Some(trait_name))?;
    builtin_member_receiver_available(object, member).then_some(member)
}

/// A borrowed structural view cannot acquire an owned receiver via trait fallback.
pub fn builtin_member_receiver_available(
    object: &Type,
    member: &rils_builtins::BuiltinMember,
) -> bool {
    !matches!(object, Type::Reference { .. })
        || member.receiver != Some(rils_builtins::ReceiverMode::Owned)
        || builtin_owner_name(object)
            .and_then(rils_builtins::builtin)
            .is_none_or(|owner| owner.structural_sequence.is_none())
}

/// Builds the type-erased ABI signature used when a built-in member is
/// lowered without retaining its concrete receiver type.
pub fn erased_builtin_member_signature(
    member: &rils_builtins::BuiltinMember,
) -> Option<FunctionSignature> {
    let signature = member.signature?;
    let receiver = match member.receiver {
        Some(rils_builtins::ReceiverMode::Owned) => Some(Type::Unknown),
        Some(rils_builtins::ReceiverMode::Shared) => Some(Type::Reference {
            mutable: false,
            inner: Box::new(Type::Unknown),
        }),
        Some(rils_builtins::ReceiverMode::Mutable) => Some(Type::Reference {
            mutable: true,
            inner: Box::new(Type::Unknown),
        }),
        None => None,
    };
    let generics = HashMap::new();
    let mut parameters = Vec::with_capacity(signature.parameters.len() + 1);
    parameters.extend(receiver);
    parameters.extend(
        signature
            .parameters
            .iter()
            .copied()
            .map(|pattern| resolve_member_pattern(pattern, &Type::Unknown, &generics)),
    );
    Some(FunctionSignature::fixed(
        parameters,
        resolve_member_pattern(signature.result, &Type::Unknown, &generics),
    ))
}

/// Signature stored in a native import for a numeric operation.
pub fn erased_intrinsic_symbol_signature(symbol: &str) -> Option<FunctionSignature> {
    let (declaration, target) = rils_builtins::intrinsic_by_symbol(symbol)?;
    let self_type = target.map(Type::Integer).unwrap_or(Type::Unknown);
    let Type::Function {
        parameters,
        return_type,
    } = intrinsic_type(declaration, self_type.clone())
    else {
        unreachable!("numeric declaration is a function");
    };
    let mut parameters = parameters.expect("numeric declaration has fixed parameters");
    if declaration.kind == rils_builtins::IntrinsicKind::Method {
        parameters.insert(0, self_type);
    }
    Some(FunctionSignature::fixed(parameters, *return_type))
}

pub fn integer_intrinsic_type(
    intrinsic: &rils_builtins::IntrinsicDeclaration,
    integer: crate::types::IntegerType,
) -> Type {
    intrinsic_type(intrinsic, Type::Integer(integer))
}

pub fn float_intrinsic_type(
    intrinsic: &rils_builtins::IntrinsicDeclaration,
    float: crate::types::FloatType,
) -> Type {
    intrinsic_type(intrinsic, Type::Float(float))
}

pub(crate) fn intrinsic_type(
    intrinsic: &rils_builtins::IntrinsicDeclaration,
    self_type: Type,
) -> Type {
    let generics = HashMap::new();
    Type::function(
        intrinsic
            .signature
            .parameters
            .iter()
            .copied()
            .map(|pattern| resolve_member_pattern(pattern, &self_type, &generics))
            .collect(),
        resolve_member_pattern(intrinsic.signature.result, &self_type, &generics),
    )
}

pub fn builtin_owner_name(object: &Type) -> Option<&'static str> {
    builtin_owner(object).map(|(owner, _, _)| owner)
}

pub fn builtin_type_name(name: &str) -> Option<&'static str> {
    let declaration = builtin_named_declaration(name)?;
    matches!(
        declaration.kind,
        rils_builtins::BuiltinKind::Primitive
            | rils_builtins::BuiltinKind::Struct
            | rils_builtins::BuiltinKind::Enum
    )
    .then_some(declaration.path)
    .filter(|_| declaration.structural_sequence.is_none())
}

pub fn builtin_trait_name(name: &str) -> Option<&'static str> {
    let declaration = builtin_named_declaration(name)?;
    (declaration.kind == rils_builtins::BuiltinKind::Trait).then_some(declaration.path)
}

pub fn builtin_named_declaration(name: &str) -> Option<&'static rils_builtins::BuiltinDeclaration> {
    rils_builtins::builtin(name)
        .or_else(|| {
            let (module, exported_name) = name.rsplit_once("::")?;
            if rils_builtins::builtin_module_members(module).contains(&exported_name) {
                rils_builtins::builtin(exported_name)
            } else {
                None
            }
        })
        .filter(|declaration| declaration.structural_sequence.is_none())
}

/// Exact native declarations, including explicitly mapped structural types.
/// References do not inherit the owned receiver's trait implementations.
pub fn builtin_type_arguments(
    object: &Type,
) -> Option<(&'static rils_builtins::BuiltinDeclaration, Vec<&Type>)> {
    if let Some((declaration, argument)) = mapped_sequence(object) {
        return Some((declaration, vec![argument]));
    }
    let (name, arguments) = match object {
        Type::Unit => ("()", Vec::new()),
        Type::Bool => ("bool", Vec::new()),
        Type::Char => ("char", Vec::new()),
        Type::Integer(integer) => (integer.name(), Vec::new()),
        Type::Float(float) => (float.name(), Vec::new()),
        Type::String => ("string", Vec::new()),
        Type::Str => ("str", Vec::new()),
        Type::Option(item) => ("Option", vec![item.as_ref()]),
        Type::Result(ok, error) => ("Result", vec![ok.as_ref(), error.as_ref()]),
        Type::Named { name, arguments } => (name.as_str(), arguments.iter().collect()),
        _ => return None,
    };
    let declaration = builtin_named_declaration(name)?;
    if declaration.structural_sequence.is_some() {
        return None;
    }
    if arguments.len() == declaration.type_parameters.len()
        && !builtin_instance_supported(declaration, object)
        && object.is_concrete_type()
    {
        return None;
    }
    if declaration.kind == rils_builtins::BuiltinKind::Primitive
        && Type::from_primitive_name(declaration.path).as_ref() != Some(object)
    {
        return None;
    }
    if matches!(object, Type::Named { .. })
        && Type::from_builtin_name(
            declaration.path,
            &arguments.iter().map(|ty| (*ty).clone()).collect::<Vec<_>>(),
        )
        .is_some()
    {
        return None;
    }
    matches!(
        declaration.kind,
        rils_builtins::BuiltinKind::Primitive
            | rils_builtins::BuiltinKind::Struct
            | rils_builtins::BuiltinKind::Enum
    )
    .then_some((declaration, arguments))
}

pub(crate) fn builtin_owner(
    object: &Type,
) -> Option<(&'static str, Type, HashMap<&'static str, Type>)> {
    if let Type::Reference { inner, .. } = object {
        return builtin_owner(inner);
    }
    if let Some((declaration, _)) = mapped_sequence(object) {
        let bindings = declaration
            .structural_sequence?
            .bindings(object)?
            .into_iter()
            .collect();
        return Some((declaration.path, object.clone(), bindings));
    }
    let (declaration, arguments) = builtin_type_arguments(object)?;
    let generics = declaration
        .type_parameters
        .iter()
        .zip(arguments)
        .map(|(parameter, argument)| (*parameter, argument.clone()))
        .collect();
    Some((declaration.path, object.clone(), generics))
}

fn mapped_sequence(object: &Type) -> Option<(&'static rils_builtins::BuiltinDeclaration, &Type)> {
    static MAPPINGS: std::sync::OnceLock<Vec<&'static rils_builtins::BuiltinDeclaration>> =
        std::sync::OnceLock::new();
    MAPPINGS
        .get_or_init(|| {
            rils_builtins::BUILTINS
                .iter()
                .filter(|item| item.structural_sequence.is_some())
                .collect()
        })
        .iter()
        .find_map(|declaration| {
            declaration
                .structural_sequence?
                .argument(object)
                .map(|argument| (*declaration, argument))
        })
}

/// Resolve a declaration pattern using its concrete owner and generic bindings.
pub fn resolve_member_pattern(
    pattern: rils_builtins::TypePattern,
    self_type: &Type,
    generics: &HashMap<&'static str, Type>,
) -> Type {
    use rils_builtins::TypePattern;
    match pattern {
        TypePattern::SelfType => self_type.clone(),
        TypePattern::Generic(name) => generics
            .get(name)
            .cloned()
            .unwrap_or_else(|| Type::Variable(name.into())),
        TypePattern::BoundGeneric { name, bounds } => {
            if let Some(replacement) = generics.get(name) {
                match replacement {
                    Type::Variable(renamed) => Type::BoundVariable {
                        name: renamed.clone(),
                        bounds: bounds
                            .iter()
                            .copied()
                            .map(|bound| resolve_member_pattern(bound, self_type, generics))
                            .collect(),
                    },
                    other => other.clone(),
                }
            } else {
                Type::BoundVariable {
                    name: name.into(),
                    bounds: bounds
                        .iter()
                        .copied()
                        .map(|bound| resolve_member_pattern(bound, self_type, generics))
                        .collect(),
                }
            }
        }
        TypePattern::Array { element, length } => Type::Array {
            element: Box::new(resolve_member_pattern(*element, self_type, generics)),
            length,
        },
        TypePattern::ArrayParameter { element, length } => {
            let element = Box::new(resolve_member_pattern(*element, self_type, generics));
            match generics.get(length) {
                Some(Type::ConstUsize(length)) => Type::Array {
                    element,
                    length: *length,
                },
                Some(Type::Variable(length)) => Type::ArrayParameter {
                    element,
                    length: length.clone(),
                },
                _ => Type::ArrayParameter {
                    element,
                    length: length.into(),
                },
            }
        }
        TypePattern::Slice(element) => Type::Slice(Box::new(resolve_member_pattern(
            *element, self_type, generics,
        ))),
        TypePattern::Option(inner) => Type::Option(Box::new(resolve_member_pattern(
            *inner, self_type, generics,
        ))),
        TypePattern::Result { ok, error } => Type::Result(
            Box::new(resolve_member_pattern(*ok, self_type, generics)),
            Box::new(resolve_member_pattern(*error, self_type, generics)),
        ),
        TypePattern::Tuple(elements) => Type::Tuple(
            elements
                .iter()
                .copied()
                .map(|element| resolve_member_pattern(element, self_type, generics))
                .collect(),
        ),
        TypePattern::Function { parameters, result } => Type::function(
            parameters
                .iter()
                .copied()
                .map(|parameter| resolve_member_pattern(parameter, self_type, generics))
                .collect(),
            resolve_member_pattern(*result, self_type, generics),
        ),
        TypePattern::Reference { mutable, inner } => Type::Reference {
            mutable,
            inner: Box::new(resolve_member_pattern(*inner, self_type, generics)),
        },
        TypePattern::Associated {
            base,
            trait_name,
            trait_arguments,
            name,
            arguments,
        } => {
            let base = resolve_member_pattern(*base, self_type, generics);
            if arguments.is_empty()
                && let Some(trait_name) = trait_name
                && let Some(target) = builtin_associated_type(&base, trait_name, name)
            {
                return target;
            }
            Type::Associated {
                base: Box::new(base),
                trait_name: trait_name.map(str::to_owned),
                trait_arguments: trait_arguments
                    .iter()
                    .copied()
                    .map(|argument| resolve_member_pattern(argument, self_type, generics))
                    .collect(),
                name: name.into(),
                arguments: arguments
                    .iter()
                    .copied()
                    .map(|argument| resolve_member_pattern(argument, self_type, generics))
                    .collect(),
            }
        }
        TypePattern::Named { path, arguments }
            if arguments.is_empty() && generics.contains_key(path) =>
        {
            generics[path].clone()
        }
        TypePattern::Named { path, arguments }
            if arguments.is_empty() && Type::from_primitive_name(path).is_some() =>
        {
            Type::from_primitive_name(path).expect("declared primitive")
        }
        TypePattern::Named { path, arguments } => Type::Named {
            name: path.into(),
            arguments: arguments
                .iter()
                .copied()
                .map(|argument| resolve_member_pattern(argument, self_type, generics))
                .collect(),
        },
        TypePattern::ConstrainedTrait {
            path,
            arguments,
            bindings,
        } => Type::ConstrainedTrait {
            name: path.into(),
            arguments: arguments
                .iter()
                .copied()
                .map(|argument| resolve_member_pattern(argument, self_type, generics))
                .collect(),
            bindings: bindings
                .iter()
                .map(|(item, pattern)| {
                    (
                        (*item).into(),
                        resolve_member_pattern(*pattern, self_type, generics),
                    )
                })
                .collect(),
        },
        TypePattern::Str => Type::Str,
        TypePattern::KeyRef(name) => match generics.get(name) {
            Some(Type::String) => Type::str_ref(),
            Some(ty) => Type::Reference {
                mutable: false,
                inner: Box::new(ty.clone()),
            },
            None => Type::Reference {
                mutable: false,
                inner: Box::new(Type::Variable(name.into())),
            },
        },
        other => resolve_type_pattern(other),
    }
}

pub fn resolve_type_pattern(pattern: rils_builtins::TypePattern) -> Type {
    use rils_builtins::TypePattern;
    match pattern {
        TypePattern::SelfType | TypePattern::AnyInteger | TypePattern::Unknown => Type::Unknown,
        TypePattern::Generic(name) => Type::Variable(name.into()),
        TypePattern::Unit => Type::Unit,
        TypePattern::Bool => Type::Bool,
        TypePattern::Char => Type::Char,
        TypePattern::String => Type::String,
        TypePattern::Str => Type::Str,
        TypePattern::KeyRef(name) => Type::Reference {
            mutable: false,
            inner: Box::new(Type::Variable(name.into())),
        },
        TypePattern::F32 => Type::Float(crate::types::FloatType::F32),
        TypePattern::F64 => Type::Float(crate::types::FloatType::F64),
        TypePattern::U32 => Type::Integer(crate::types::IntegerType::U32),
        TypePattern::U64 => Type::Integer(crate::types::IntegerType::U64),
        TypePattern::U8 => Type::Integer(crate::types::IntegerType::U8),
        TypePattern::Usize => Type::USIZE,
        TypePattern::Named { path, arguments }
            if arguments.is_empty() && Type::from_primitive_name(path).is_some() =>
        {
            Type::from_primitive_name(path).expect("declared primitive")
        }
        TypePattern::Named { path, arguments } => Type::Named {
            name: path.into(),
            arguments: arguments
                .iter()
                .copied()
                .map(resolve_type_pattern)
                .collect(),
        },
        TypePattern::ConstrainedTrait {
            path,
            arguments,
            bindings,
        } => Type::ConstrainedTrait {
            name: path.into(),
            arguments: arguments
                .iter()
                .copied()
                .map(resolve_type_pattern)
                .collect(),
            bindings: bindings
                .iter()
                .map(|(item, pattern)| ((*item).into(), resolve_type_pattern(*pattern)))
                .collect(),
        },
        TypePattern::BoundGeneric { name, bounds } => Type::BoundVariable {
            name: name.into(),
            bounds: bounds.iter().copied().map(resolve_type_pattern).collect(),
        },
        TypePattern::Array { element, length } => Type::Array {
            element: Box::new(resolve_type_pattern(*element)),
            length,
        },
        TypePattern::ArrayParameter { element, length } => Type::ArrayParameter {
            element: Box::new(resolve_type_pattern(*element)),
            length: length.into(),
        },
        TypePattern::Slice(element) => Type::Slice(Box::new(resolve_type_pattern(*element))),
        TypePattern::Option(inner) => Type::Option(Box::new(resolve_type_pattern(*inner))),
        TypePattern::Result { ok, error } => Type::Result(
            Box::new(resolve_type_pattern(*ok)),
            Box::new(resolve_type_pattern(*error)),
        ),
        TypePattern::Tuple(elements) => {
            Type::Tuple(elements.iter().copied().map(resolve_type_pattern).collect())
        }
        TypePattern::Function { parameters, result } => Type::function(
            parameters
                .iter()
                .copied()
                .map(resolve_type_pattern)
                .collect(),
            resolve_type_pattern(*result),
        ),
        TypePattern::Reference { mutable, inner } => Type::Reference {
            mutable,
            inner: Box::new(resolve_type_pattern(*inner)),
        },
        TypePattern::Associated {
            base,
            trait_name,
            trait_arguments,
            name,
            arguments,
        } => Type::Associated {
            base: Box::new(resolve_type_pattern(*base)),
            trait_name: trait_name.map(str::to_owned),
            trait_arguments: trait_arguments
                .iter()
                .copied()
                .map(resolve_type_pattern)
                .collect(),
            name: name.into(),
            arguments: arguments
                .iter()
                .copied()
                .map(resolve_type_pattern)
                .collect(),
        },
    }
}

#[cfg(test)]
#[path = "../tests/unit/standard_library.rs"]
mod tests;
