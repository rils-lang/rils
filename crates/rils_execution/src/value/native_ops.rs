//! Adapters between general native method registration and current Value APIs.

use super::{NativeObject, Value};

pub const CLONE: &str = "Clone::clone";
pub const EQUAL: &str = "PartialEq::eq";
pub const DISPLAY: &str = "Display::fmt";
pub const NEXT: &str = "Iterator::next";

pub fn is_iterator(value: &Value) -> bool {
    has_method(value, NEXT).unwrap_or(false)
}

/// Inspect a native receiver's required trait methods, including a borrowed place.
/// This is dispatch evidence only: callers must retain the receiver's type and
/// must not infer an owning trait implementation for a reference to that place.
pub fn has_registered_trait_methods(value: &Value, required: &crate::Type) -> bool {
    let crate::Type::Named { name, arguments } = required else {
        return false;
    };
    if !arguments.is_empty() {
        return false;
    }
    let Some(declaration) = rils_frontend::standard_library::builtin_trait_name(name)
        .and_then(rils_builtins::builtin)
        .filter(|declaration| declaration.kind == rils_builtins::BuiltinKind::Trait)
    else {
        return false;
    };
    let Some(trait_name) = declaration.path.rsplit("::").next() else {
        return false;
    };
    let mut methods = declaration
        .members
        .iter()
        .filter(|member| member.required && member.kind == rils_builtins::BuiltinMemberKind::Method)
        .peekable();
    methods.peek().is_some()
        && methods.all(|member| {
            has_method(value, &format!("{trait_name}::{}", member.name)).unwrap_or(false)
        })
}

/// Inspect method registration without cloning or decoding the receiver payload.
pub fn has_method(value: &Value, symbol: &str) -> Result<bool, String> {
    if declared_method(value, symbol).is_some() {
        return Ok(true);
    }
    if let Some(reference) = value.as_reference() {
        return reference.has_native_method(symbol);
    }
    match value {
        Value::Native(object) => Ok(object.descriptor().has_method(symbol)),
        Value::Dynamic(object) => {
            let Some(codec) = object
                .descriptor()
                .metadata::<super::record_codec::NativeRecordCodec>()
            else {
                return Ok(false);
            };
            Ok(codec
                .registered_type(object.descriptor().layout())?
                .is_some_and(|descriptor| descriptor.has_method(symbol)))
        }
        Value::HostObject(_) => Ok(false),
    }
}

/// Resolve a trait operation through its receiver's shared native declaration.
pub(crate) fn declared_method(
    value: &Value,
    symbol: &str,
) -> Option<&'static rils_builtins::BuiltinMember> {
    let (owner, method) = symbol.rsplit_once("::")?;
    let owner = rils_frontend::standard_library::builtin_trait_name(owner)?;
    let ty = crate::Type::of_value(value)?;
    let declaration =
        rils_builtins::builtin(rils_frontend::standard_library::builtin_owner_name(&ty)?)?;
    if declaration.native_instances.is_empty() {
        return None;
    }
    let member =
        rils_frontend::standard_library::builtin_trait_member_for_type(&ty, owner, method)?;
    member.native_bridge.then_some(member)
}

pub fn clone_owned(object: &NativeObject) -> Result<NativeObject, String> {
    if object.descriptor().is_copy() {
        return object.copy_owned();
    }
    match object.call(CLONE, &[]).ok_or_else(|| {
        format!(
            "native type {} does not implement Clone",
            object.descriptor().rils_type()
        )
    })?? {
        Value::Native(clone) => Ok(clone),
        _ => Err("native Clone must return a native value".into()),
    }
}

pub fn equal(left: &NativeObject, right: &NativeObject) -> Result<bool, String> {
    if left.descriptor().rils_type() != right.descriptor().rils_type() {
        return Ok(false);
    }
    let left_has_method = left.descriptor().has_method(EQUAL);
    let right_has_method = right.descriptor().has_method(EQUAL);
    if left_has_method != right_has_method {
        return Err(format!(
            "{} has incompatible native equality registrations",
            left.descriptor().rils_type()
        ));
    }
    if !left_has_method {
        return Value::Native(left.clone()).try_equal(&Value::Native(right.clone()));
    }
    let result = left
        .call(EQUAL, &[Value::Native(right.clone())])
        .ok_or_else(|| {
            format!(
                "{} has no registered native equality",
                left.descriptor().rils_type()
            )
        })??;
    result
        .get_cloned::<bool>()
        .map_err(|_| "native equality must return bool".to_owned())
}

pub fn next(object: &NativeObject) -> Option<Result<Option<Value>, String>> {
    object
        .call(NEXT, &[])
        .map(|result| super::dynamic_option::take_owned(result?))
}
