//! Owned native layout registrations, without runtime objects or method tables.
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

use crate::Type;
use rils_value::{DynamicLayout, LayoutContext};

/// Providers publish an immutable snapshot before deferred resolution begins.
pub trait NativeLayoutProvider {
    fn snapshot(&self) -> NativeLayoutSnapshot;
}

#[derive(Clone, Default)]
pub struct NativeLayoutSnapshot {
    pub(crate) layouts: HashMap<Type, Result<Rc<DynamicLayout>, String>>,
    factories: &'static [rils_native::LayoutRegistration],
}

impl NativeLayoutSnapshot {
    pub fn register(&mut self, layout: Rc<DynamicLayout>) {
        let ty = layout.rils_type().clone();
        if self.layouts.contains_key(&ty) {
            self.layouts.insert(
                ty.clone(),
                Err(format!("ambiguous native declaration for {ty}")),
            );
        } else {
            self.layouts.insert(ty, Ok(layout));
        }
    }

    pub fn with_factories(mut self, factories: &'static [rils_native::LayoutRegistration]) -> Self {
        self.factories = factories;
        self
    }

    pub(super) fn layout(
        &self,
        ty: &Type,
        context: &LayoutContext,
    ) -> Option<Result<Rc<DynamicLayout>, String>> {
        self.layouts.get(ty).cloned().or_else(|| {
            self.factories
                .iter()
                .find(|factory| (factory.matches)(ty))
                .and_then(|factory| (factory.layout)(ty, context))
        })
    }

    pub(super) fn equivalent(&self, other: &Self, ty: &Type) -> bool {
        match (self.layouts.get(ty), other.layouts.get(ty)) {
            (Some(Ok(left)), Some(Ok(right))) => left.compatible_with(right),
            (None, None) => std::ptr::eq(self.factories, other.factories),
            _ => false,
        }
    }

    pub(super) fn equivalent_families(
        &self,
        other: &Self,
        families: &HashSet<String>,
        ignores: impl Fn(&Type) -> bool,
    ) -> bool {
        self.layouts.keys().chain(other.layouts.keys()).all(|ty| {
            !matches!(ty, Type::Named { name, .. } if families.contains(name))
                || self.equivalent(other, ty)
                || ignores(ty)
        })
    }
}
