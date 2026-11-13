//! Declaration-selected cursor publication and registered receiver calls.
use std::{cell::RefCell, collections::HashMap, rc::Rc};

use crate::{Type, Value, value::NativeType};

pub(crate) fn item_type(ty: &Type) -> Option<Type> {
    super::native::cursor_item_type(ty)
}

pub(crate) fn descriptor(ty: &Type) -> Result<Rc<NativeType>, String> {
    // Generated registrations contain method pointers and a logical type, never
    // source values, codecs, or declarations from an Engine's environment.
    thread_local! {
        static DESCRIPTORS: RefCell<HashMap<Type, Rc<NativeType>>> = RefCell::new(HashMap::new());
    }
    if let Some(descriptor) = DESCRIPTORS.with(|cache| cache.borrow().get(ty).cloned()) {
        return Ok(descriptor);
    }
    let descriptor = super::native::cursor_descriptor(ty)
        .ok_or_else(|| format!("{ty} has no declared cursor storage"))??;
    DESCRIPTORS.with(|cache| cache.borrow_mut().insert(ty.clone(), descriptor.clone()));
    Ok(descriptor)
}

/// Invoke a declaration-generated method without another adapter implementation.
/// The callback registered in the descriptor calls the standard-library body;
/// it must never re-enter this symbol dispatcher.
pub(crate) fn call_registered(symbol: &str, arguments: &[Value]) -> Result<Value, String> {
    let (owner, member) = rils_builtins::native_member_owner(symbol)
        .ok_or_else(|| format!("native method `{symbol}` has no declaration"))?;
    let receiver = arguments
        .first()
        .ok_or_else(|| format!("native method `{symbol}` requires a receiver"))?;
    let ty = Type::of_value(receiver).ok_or("native receiver has no concrete type")?;
    if rils_frontend::standard_library::builtin_owner_name(&ty) != Some(owner.path) {
        return Err(format!(
            "native method `{symbol}` requires {}, found {ty}",
            owner.path
        ));
    }
    super::native_trait::call_registered_member(owner, member, arguments)
}
