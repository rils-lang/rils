//! Declaration context shared by owned native calls and storage boundaries.

use std::{cell::RefCell, rc::Rc};

use crate::{
    Type,
    environment::Environment,
    value::{
        EnumType, HostType, StructType, Value, record_layout::RecordLayoutResolver,
        runtime_layouts::HostLayoutProvider, storage::TypedStorageContext,
    },
};
use rils_value::DynamicLayout;

mod copy;

#[derive(Clone, Default)]
pub struct NativeOwnedContext {
    pub structs: Vec<Rc<StructType>>,
    pub enums: Vec<Rc<EnumType>>,
    pub hosts: Vec<Rc<HostType>>,
    #[doc(hidden)]
    pub layout_cache: Option<Rc<RefCell<RecordLayoutResolver>>>,
}

impl NativeOwnedContext {
    pub fn syntax_constructor(&self, role: &str, arguments: Vec<Value>) -> Result<Value, String> {
        let (_, member) = rils_frontend::standard_library::syntax_constructor(role)
            .ok_or_else(|| format!("no unique declared constructor for syntax {role}"))?;
        let symbol = member
            .native_symbol
            .ok_or("syntax constructor has no native symbol")?;
        super::call_native_constructor_symbol(symbol, arguments, self, None)
            .ok_or_else(|| format!("syntax constructor {symbol} has no native bridge"))?
    }

    pub fn from_environment(environment: &Environment) -> Self {
        environment.cached_native_context()
    }

    pub fn layout(&self, ty: &Type) -> Result<Rc<DynamicLayout>, String> {
        self.storage().layout(ty)
    }

    pub fn storage(&self) -> TypedStorageContext<'_> {
        TypedStorageContext::with_hosts_and_cache(
            &self.structs,
            &self.enums,
            &self.hosts,
            self.layout_cache.as_deref(),
        )
    }

    pub fn empty_collection(&self, ty: &Type) -> Result<Value, String> {
        if !ty.is_concrete_type() {
            return Err(format!("cannot infer the complete collection type: {ty}"));
        }
        let Type::Named { name, .. } = ty else {
            return Err(format!("{ty} has no declared empty constructor"));
        };
        let symbol = rils_frontend::standard_library::empty_native_constructor_symbol(name)
            .ok_or_else(|| format!("{ty} has no declared empty constructor"))?;
        super::call_native_constructor_symbol(symbol, Vec::new(), self, Some(ty))
            .ok_or_else(|| format!("{ty} has no native empty constructor"))?
    }

    pub fn none(&self, item: &Type) -> Result<Value, String> {
        self.storage()
            .construct_option(&Type::Option(Box::new(item.clone())), None)
    }
}

pub(crate) fn resolve_layout(
    ty: &Type,
    structs: &[Rc<StructType>],
    enums: &[Rc<EnumType>],
    hosts: &[Rc<HostType>],
) -> Result<Rc<DynamicLayout>, String> {
    let provider = HostLayoutProvider::new(hosts);
    RecordLayoutResolver::with_provider(structs, enums, Some(&provider)).resolve(ty)
}
