//! Owned declaration handles shared by all lexical and module environments.

use crate::{
    Type,
    value::{Declaration, EnumType, HostType, StructType},
};
use rils_frontend::semantic::DeclarationTypeResolver;
use std::{cell::RefCell, collections::HashMap, rc::Rc, sync::Arc};

#[derive(Default)]
pub(super) struct TypeDeclarations {
    values: RefCell<HashMap<String, Declaration>>,
    resolver: Rc<RefCell<DeclarationTypeResolver>>,
    resolver_snapshot: RefCell<Option<Arc<DeclarationTypeResolver>>>,
    native_context_cache: RefCell<Option<crate::runtime_builtins::NativeOwnedContext>>,
    pub(super) source_methods:
        RefCell<HashMap<rils_frontend::semantic::SourceMethodId, Rc<crate::value::UserFunction>>>,
}

impl TypeDeclarations {
    pub(super) fn scoped_member_visible(
        &self,
        owner: &[String],
        name: &str,
        caller: &[String],
    ) -> bool {
        self.resolver
            .borrow()
            .scoped_module_members(owner, caller)
            .any(|member| member == name)
    }

    pub(super) fn scoped_member_names(&self, owner: &[String], caller: &[String]) -> Vec<String> {
        self.resolver
            .borrow()
            .scoped_module_members(owner, caller)
            .map(str::to_owned)
            .collect()
    }

    pub(super) fn module_data_slot(
        &self,
        name: &str,
        module: &[String],
        context: &crate::runtime_builtins::NativeOwnedContext,
    ) -> Result<super::StorageRef, String> {
        let resolver = self.resolver.borrow();
        let (_, item) = resolver
            .data_path(name, module)
            .ok_or_else(|| format!("missing module data `{name}`"))?;
        let data = item.value.as_ref().map_err(|e| e.message.clone())?;
        let value = crate::constant_data::materialize(data, &item.ty, context)?;
        let slot = super::StorageSlot::from_module_value(
            value,
            item.mutable,
            matches!(item.kind, rils_frontend::ast::BindingKind::Const(_)),
            item.ty.clone(),
        );
        Ok(Rc::new(RefCell::new(slot)))
    }

    pub(super) fn data_owner(
        &self,
        path: &str,
        module: &[String],
    ) -> Option<(Vec<String>, String)> {
        let resolver = self.resolver.borrow();
        let (canonical, item) = resolver.data_path(path, module)?;
        Some((item.owner.clone(), canonical.rsplit("::").next()?.into()))
    }

    pub(super) fn is_direct_module_let(&self, path: &str, module: &[String]) -> bool {
        self.resolver
            .borrow()
            .direct_module_let(path, module)
            .is_some()
    }

    pub(super) fn inaccessible_module_let(
        &self,
        name: &str,
        module: &[String],
        caller: &[String],
    ) -> Option<String> {
        self.resolver
            .borrow()
            .inaccessible_module_let(name, module, caller)
    }

    pub(super) fn register(&self, value: &Declaration) {
        let (name, declaration) = match value {
            Declaration::StructType(value) => (&value.name, Declaration::StructType(value.clone())),
            Declaration::EnumType(value) => (&value.name, Declaration::EnumType(value.clone())),
            Declaration::TraitType(value) => (&value.name, Declaration::TraitType(value.clone())),
            Declaration::TypeAlias(value) => (&value.name, Declaration::TypeAlias(value.clone())),
            Declaration::HostType(value) => {
                self.resolver
                    .borrow_mut()
                    .extend_host_type(&value.name, value.copy);
                *self.resolver_snapshot.borrow_mut() = None;
                (&value.name, Declaration::HostType(value.clone()))
            }
            _ => return,
        };
        self.values.borrow_mut().insert(name.clone(), declaration);
        *self.native_context_cache.borrow_mut() = None;
    }

    pub(super) fn get(&self, name: &str) -> Option<Declaration> {
        self.values.borrow().get(name).cloned()
    }

    pub(super) fn imported_type(&self, path: &[String], module: &[String]) -> Option<Declaration> {
        let resolver = self.resolver.borrow();
        self.get(resolver.imported_type_path(path, module)?)
    }

    pub(super) fn definitions(&self) -> (Vec<Rc<StructType>>, Vec<Rc<EnumType>>) {
        let mut structs = Vec::new();
        let mut enums = Vec::new();
        for declaration in self.values.borrow().values() {
            match declaration {
                Declaration::StructType(value) => structs.push(value.clone()),
                Declaration::EnumType(value) => enums.push(value.clone()),
                _ => {}
            }
        }
        (structs, enums)
    }

    pub(super) fn set_resolver(&self, mut resolver: DeclarationTypeResolver) {
        for host in self.host_definitions() {
            resolver.extend_host_type(&host.name, host.copy);
        }
        self.resolver.borrow_mut().extend(resolver);
        *self.resolver_snapshot.borrow_mut() = None;
        *self.native_context_cache.borrow_mut() = None;
    }

    pub(super) fn invalidate_layout_cache(&self) {
        *self.native_context_cache.borrow_mut() = None;
    }

    pub(super) fn cached_native_context(&self) -> crate::runtime_builtins::NativeOwnedContext {
        let mut slot = self.native_context_cache.borrow_mut();
        slot.get_or_insert_with(|| {
            let (structs, enums) = self.definitions();
            let hosts = self.host_definitions();
            let provider = crate::value::runtime_layouts::HostLayoutProvider::new(&hosts);
            let resolver = crate::value::record_layout::RecordLayoutResolver::with_provider(
                &structs,
                &enums,
                Some(&provider),
            );
            crate::runtime_builtins::NativeOwnedContext {
                structs,
                enums,
                hosts,
                layout_cache: Some(Rc::new(RefCell::new(resolver))),
            }
        })
        .clone()
    }

    pub(super) fn host_definitions(&self) -> Vec<Rc<HostType>> {
        self.values
            .borrow()
            .values()
            .filter_map(|declaration| match declaration {
                Declaration::HostType(value) => Some(value.clone()),
                _ => None,
            })
            .collect()
    }

    pub(super) fn copy_policy(&self) -> crate::value::copy_policy::CopyPolicy {
        crate::value::copy_policy::CopyPolicy::Declared(self.resolver.clone())
    }

    pub(super) fn resolver(&self) -> Arc<DeclarationTypeResolver> {
        let mut slot = self.resolver_snapshot.borrow_mut();
        Arc::clone(slot.get_or_insert_with(|| Arc::new(self.resolver.borrow().clone())))
    }

    pub(super) fn variant_path(&self, name: &str, module: &[String]) -> Option<Vec<String>> {
        self.resolver.borrow().variant_path(name, module)
    }

    pub(super) fn copy_fields_eligible(&self, ty: &Type) -> bool {
        self.resolver.borrow().copy_fields_eligible(ty)
    }

    pub(super) fn qualify_projections(
        &self,
        ty: &Type,
        bounds: &HashMap<String, Vec<Type>>,
        module: &[String],
    ) -> Type {
        self.resolver
            .borrow()
            .qualify_projections(ty, bounds, module)
    }

    pub(super) fn resolve(&self, ty: &Type, module: &[String]) -> Type {
        self.resolver.borrow().resolve(ty, module)
    }

    pub(super) fn resolve_canonical(&self, ty: &Type) -> Type {
        self.resolver.borrow().resolve_canonical(ty)
    }

    pub(super) fn is_declared_type(&self, name: &str) -> bool {
        self.resolver.borrow().is_declared_type(name)
    }

    pub(super) fn trait_obligation(&self, target: &Type, required: &Type) -> bool {
        self.resolver.borrow().trait_obligation(target, required)
            == rils_frontend::semantic::TraitObligation::Satisfied
    }

    pub(super) fn declared_value_traits(&self, name: &str) -> std::collections::HashSet<String> {
        let resolver = self.resolver.borrow();
        let mut traits = std::collections::HashSet::new();
        if resolver.declares_trait(name, "Copy") {
            traits.insert("Copy".into());
        }
        if resolver.declares_trait(name, "Clone") {
            traits.insert("Clone".into());
        }
        traits
    }

    pub(super) fn inaccessible_type(&self, ty: &Type, module: &[String]) -> Option<String> {
        self.resolver.borrow().inaccessible_type(ty, module)
    }
}
