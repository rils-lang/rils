//! Shared `core::ops::Deref` / `core::ops::DerefMut` target and auto-deref queries.

use super::*;

pub const MAX_DEREF_DEPTH: usize = 32;

impl DeclarationTypeResolver {
    /// Returns `<ty as core::ops::Deref>::Target` for non-reference types implementing `Deref`.
    pub fn deref_target(&self, ty: &Type) -> Option<Type> {
        if let Type::Named { name, arguments } = ty
            && matches!(name.as_str(), "Box" | "core::boxed::Box")
            && arguments.len() == 1
            && !self.is_declared_type(name)
        {
            return Some(arguments[0].clone());
        }
        if matches!(
            ty,
            Type::Reference { .. }
                | Type::Unknown
                | Type::Variable(_)
                | Type::Unit
                | Type::Bool
                | Type::Char
                | Type::Str
                | Type::Integer(_)
                | Type::Float(_)
                | Type::IntegerVariable(_)
                | Type::FloatVariable(_)
        ) {
            return None;
        }
        if let Some(cached) = self.cached_deref_target(ty) {
            return cached;
        }
        let result = self
            .projection(
                ty,
                Some(&Type::named("Deref")),
                "Target",
                &[],
                &mut HashSet::new(),
            )
            .or_else(|| {
                if !self.is_declared_type("Deref") {
                    return None;
                }
                self.projection(
                    ty,
                    Some(&Type::named("core::ops::Deref")),
                    "Target",
                    &[],
                    &mut HashSet::new(),
                )
            });
        self.store_deref_target(ty.clone(), result.clone());
        result
    }

    /// Returns `true` when non-reference type `ty` implements `core::ops::DerefMut`.
    pub fn implements_deref_mut(&self, ty: &Type) -> bool {
        if let Type::Named { name, arguments } = ty
            && matches!(name.as_str(), "Box" | "core::boxed::Box")
            && arguments.len() == 1
            && !self.is_declared_type(name)
        {
            return true;
        }
        if matches!(
            ty,
            Type::Reference { .. } | Type::Unknown | Type::Variable(_)
        ) {
            return false;
        }
        self.implements_trait(ty, "DerefMut") || self.implements_trait(ty, "core::ops::DerefMut")
    }

    /// Peels a single dereference layer (`&T`/`&mut T` or `Deref::Target`).
    pub fn deref_step(&self, ty: &Type) -> Option<Type> {
        match ty {
            Type::Reference { inner, .. } => Some((**inner).clone()),
            other => self.deref_target(other),
        }
    }

    /// Returns `true` if `ty` directly declares field `field` (without crossing a `Deref` trait).
    pub fn has_direct_field(&self, ty: &Type, field: &str) -> bool {
        if let Type::Tuple(elements) = ty {
            return field
                .parse::<usize>()
                .ok()
                .is_some_and(|index| index < elements.len());
        }
        let Type::Named { name, .. } = ty else {
            return false;
        };
        if self
            .fields
            .get(name)
            .is_some_and(|fields| fields.members.contains_key(field))
        {
            return true;
        }
        !self.is_declared_type(name)
            && crate::standard_library::builtin_member_for_type(ty, field)
                .is_some_and(|member| member.kind == rils_builtins::BuiltinMemberKind::Field)
    }

    /// Peels references and `Deref::Target` layers until reaching a type that directly declares
    /// `field` (or cannot be dereferenced further).
    pub fn peel_deref_for_field(&self, ty: &Type, field: &str) -> Type {
        let mut current = ty.clone();
        let mut visited = HashSet::new();
        for _ in 0..MAX_DEREF_DEPTH {
            if !visited.insert(current.to_string()) {
                break;
            }
            if let Type::Reference { inner, .. } = current {
                current = *inner;
                continue;
            }
            if self.has_direct_field(&current, field) {
                break;
            }
            let Some(next) = self.deref_target(&current) else {
                break;
            };
            current = next;
        }
        current
    }

    /// Peels all `Type::Reference` and `Deref::Target` layers with a cycle guard.
    pub fn peel_deref_chain(&self, ty: &Type) -> Type {
        let mut current = ty.clone();
        let mut visited = HashSet::new();
        for _ in 0..MAX_DEREF_DEPTH {
            if !visited.insert(current.to_string()) {
                break;
            }
            let Some(next) = self.deref_step(&current) else {
                break;
            };
            current = next;
        }
        current
    }

    /// Returns `true` if `ty` directly declares or implements `member` without peeling another
    /// `Deref` trait layer.
    pub(crate) fn has_direct_member(&self, ty: &Type, member: &str) -> bool {
        if let Type::Named { name, .. } = ty
            && self
                .fields
                .get(name)
                .is_some_and(|fields| fields.members.contains_key(member))
        {
            return true;
        }
        if let Type::Tuple(elements) = ty
            && member
                .parse::<usize>()
                .ok()
                .is_some_and(|index| index < elements.len())
        {
            return true;
        }
        if self.has_inherent_method(ty, member) {
            return true;
        }
        if self.builtin_impl_method(ty, None, member).is_some() {
            return true;
        }
        if let Some(index) = self.impl_index() {
            if let Some(indices) = index.by_method.get(member)
                && indices.iter().any(|&idx| {
                    self.match_implementation_with_header(
                        &self.implementations[idx],
                        &index.headers[idx],
                        ty,
                        None,
                    )
                    .is_some()
                })
            {
                return true;
            }
        } else if self.implementations.iter().any(|declaration| {
            declaration.methods.iter().any(|name| name == member)
                && self.match_implementation(declaration, ty, None).is_some()
        }) {
            return true;
        }
        if !matches!(ty, Type::Named { name, .. } if self.is_declared_type(name)) {
            if matches!(ty, Type::Integer(_) | Type::IntegerVariable(_))
                && rils_builtins::integer_method(member).is_some()
            {
                return true;
            }
            if matches!(ty, Type::Float(_) | Type::FloatVariable(_))
                && rils_builtins::float_method(member).is_some()
            {
                return true;
            }
            if crate::standard_library::builtin_member_for_type(ty, member).is_some() {
                return true;
            }
            if member == "clone"
                && !matches!(ty, Type::Str | Type::Slice(_))
                && self.implements_trait(ty, "core::clone::Clone")
            {
                return true;
            }
            if crate::standard_library::builtin_default_method_for_type(ty, member).is_some() {
                return true;
            }
            if !crate::standard_library::native_trait_method_candidates(member, |owner| {
                ty.is_concrete_type() && self.implements_trait(ty, owner)
            })
            .is_empty()
            {
                return true;
            }
        }
        false
    }

    /// Resolves the auto-deref target type for `.member` access (peeling both references and
    /// `Deref::Target` layers while preserving outer members such as `Box::into_inner`).
    pub fn resolve_member_target(&self, receiver: &Type, member: &str) -> (Type, bool) {
        let mut current = receiver.clone();
        let mut crossed_deref = false;
        let mut visited = HashSet::new();
        for _ in 0..MAX_DEREF_DEPTH {
            if !visited.insert(current.to_string()) {
                break;
            }
            if let Type::Reference { mutable, inner } = &current {
                if !*mutable
                    && member == "clone"
                    && matches!(inner.as_ref(), Type::Str | Type::Slice(_))
                {
                    break;
                }
                let has_ref_impl = if let Some(index) = self.impl_index() {
                    index.by_method.get(member).is_some_and(|indices| {
                        indices.iter().any(|&idx| {
                            self.match_implementation_with_header(
                                &self.implementations[idx],
                                &index.headers[idx],
                                &current,
                                None,
                            )
                            .is_some()
                        })
                    })
                } else {
                    self.implementations.iter().any(|declaration| {
                        declaration.methods.iter().any(|name| name == member)
                            && self
                                .match_implementation(declaration, &current, None)
                                .is_some()
                    })
                };
                if has_ref_impl {
                    break;
                }
                current = (**inner).clone();
                continue;
            }
            if self.has_direct_member(&current, member) {
                break;
            }
            let Some(next) = self.deref_target(&current) else {
                break;
            };
            crossed_deref = true;
            current = next;
        }
        (current, crossed_deref)
    }
}
