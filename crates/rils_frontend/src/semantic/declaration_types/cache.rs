//! Query memoization and pre-resolved implementation indices for `DeclarationTypeResolver`.
use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    sync::{Arc, RwLock},
};

use super::*;

thread_local! {
    /// Prevents re-entrant index construction when an impl header contains a
    /// type projection that calls back into `DeclarationTypeResolver::projection`.
    static BUILDING_INDEX: Cell<bool> = const { Cell::new(false) };
}

struct BuildGuard;

impl BuildGuard {
    fn try_enter() -> Option<Self> {
        BUILDING_INDEX.with(|flag| {
            if flag.get() {
                None
            } else {
                flag.set(true);
                Some(Self)
            }
        })
    }
}

impl Drop for BuildGuard {
    fn drop(&mut self) {
        BUILDING_INDEX.with(|flag| flag.set(false));
    }
}

#[derive(Debug)]
pub(super) struct ResolvedImplHeader {
    pub(super) target: Type,
    pub(super) trait_type: Type,
    pub(super) trait_instance: Type,
}

#[derive(Default, Debug)]
pub(super) struct TraitImplBucket {
    pub(super) by_target: HashMap<String, Vec<usize>>,
    pub(super) blankets: Vec<usize>,
}

#[derive(Debug)]
pub(super) struct ImplIndex {
    pub(super) headers: Vec<ResolvedImplHeader>,
    pub(super) by_trait: HashMap<String, TraitImplBucket>,
    pub(super) wildcard_traits: Vec<usize>,
    pub(super) by_method: HashMap<String, Vec<usize>>,
    pub(super) by_assoc_type: HashMap<String, Vec<usize>>,
    pub(super) source_impls: Vec<usize>,
    pub(super) inherent_targets: Vec<Type>,
    pub(super) inherent_by_method: HashMap<String, Vec<usize>>,
    pub(super) inherent_by_target: HashMap<String, Vec<usize>>,
    pub(super) inherent_blankets: Vec<usize>,
}

#[derive(Default, Debug)]
pub(super) struct ResolverCaches {
    pub(super) impl_index: Option<Arc<ImplIndex>>,
    pub(super) obligations: HashMap<(Type, Type), TraitObligation>,
    pub(super) deref_targets: HashMap<Type, Option<Type>>,
}

pub(super) type SharedCaches = Arc<RwLock<ResolverCaches>>;

pub(super) fn new_shared_caches() -> SharedCaches {
    Arc::new(RwLock::new(ResolverCaches::default()))
}

impl ImplIndex {
    fn build(resolver: &DeclarationTypeResolver) -> Self {
        let mut headers = Vec::with_capacity(resolver.implementations.len());
        let mut by_trait: HashMap<String, TraitImplBucket> = HashMap::new();
        let mut wildcard_traits = Vec::new();
        let mut by_method: HashMap<String, Vec<usize>> = HashMap::new();
        let mut by_assoc_type: HashMap<String, Vec<usize>> = HashMap::new();
        let mut source_impls = Vec::new();

        for (idx, declaration) in resolver.implementations.iter().enumerate() {
            let target = resolver.resolve(&declaration.target, &declaration.module);
            let trait_type = resolver.resolve(&declaration.trait_type, &declaration.module);
            let trait_instance = resolver
                .trait_instance(&target, &trait_type)
                .unwrap_or_else(|| trait_type.clone());

            if let Some(trait_key) = resolver.trait_head_key(&trait_type) {
                let bucket = by_trait.entry(trait_key).or_default();
                if let Some(target_key) = resolver.target_head_key(&target) {
                    bucket.by_target.entry(target_key).or_default().push(idx);
                } else {
                    bucket.blankets.push(idx);
                }
            } else {
                wildcard_traits.push(idx);
            }

            for method in &declaration.methods {
                by_method.entry(method.clone()).or_default().push(idx);
            }

            let mut assoc_names = HashSet::new();
            for assoc in &declaration.associated_types {
                assoc_names.insert(assoc.name.as_str());
            }
            if let Type::Named { name, .. } = &trait_type
                && let Some(required) = resolver.traits.get(name)
            {
                for assoc in &required.associated_types {
                    assoc_names.insert(assoc.name.as_str());
                }
            }
            for assoc_name in assoc_names {
                by_assoc_type
                    .entry(assoc_name.to_owned())
                    .or_default()
                    .push(idx);
            }

            if declaration.builtin_id.is_none() {
                source_impls.push(idx);
            }

            headers.push(ResolvedImplHeader {
                target,
                trait_type,
                trait_instance,
            });
        }

        let mut inherent_targets = Vec::with_capacity(resolver.inherent_methods.len());
        let mut inherent_by_method: HashMap<String, Vec<usize>> = HashMap::new();
        let mut inherent_by_target: HashMap<String, Vec<usize>> = HashMap::new();
        let mut inherent_blankets = Vec::new();
        for (idx, decl) in resolver.inherent_methods.iter().enumerate() {
            let resolved_target = resolver.resolve(&decl.target, &decl.module);
            if let Some(target_key) = resolver.target_head_key(&resolved_target) {
                inherent_by_target.entry(target_key).or_default().push(idx);
            } else {
                inherent_blankets.push(idx);
            }
            inherent_targets.push(resolved_target);
            for method_name in decl.methods.keys() {
                inherent_by_method
                    .entry(method_name.clone())
                    .or_default()
                    .push(idx);
            }
        }

        Self {
            headers,
            by_trait,
            wildcard_traits,
            by_method,
            by_assoc_type,
            source_impls,
            inherent_targets,
            inherent_by_method,
            inherent_by_target,
            inherent_blankets,
        }
    }

    pub(super) fn for_each_inherent_for_target(
        &self,
        resolver: &DeclarationTypeResolver,
        target: &Type,
        mut visit: impl FnMut(usize) -> bool,
    ) {
        if let Some(target_key) = resolver.target_head_key(target) {
            if let Some(indices) = self.inherent_by_target.get(&target_key) {
                for &idx in indices {
                    if !visit(idx) {
                        return;
                    }
                }
            }
            for &idx in &self.inherent_blankets {
                if !visit(idx) {
                    return;
                }
            }
        } else {
            for idx in 0..self.inherent_targets.len() {
                if !visit(idx) {
                    return;
                }
            }
        }
    }

    pub(super) fn for_each_trait_candidate(
        &self,
        resolver: &DeclarationTypeResolver,
        required: &Type,
        target: &Type,
        mut visit: impl FnMut(usize) -> bool,
    ) {
        let Some(trait_key) = resolver.trait_head_key(required) else {
            for idx in 0..self.headers.len() {
                if !visit(idx) {
                    return;
                }
            }
            return;
        };
        if let Some(bucket) = self.by_trait.get(&trait_key) {
            if let Some(target_key) = resolver.target_head_key(target) {
                if let Some(indices) = bucket.by_target.get(&target_key) {
                    for &idx in indices {
                        if !visit(idx) {
                            return;
                        }
                    }
                }
                for &idx in &bucket.blankets {
                    if !visit(idx) {
                        return;
                    }
                }
            } else {
                for indices in bucket.by_target.values() {
                    for &idx in indices {
                        if !visit(idx) {
                            return;
                        }
                    }
                }
                for &idx in &bucket.blankets {
                    if !visit(idx) {
                        return;
                    }
                }
            }
        }
        for &idx in &self.wildcard_traits {
            if !visit(idx) {
                return;
            }
        }
    }

    pub(super) fn for_each_trait_impl(
        &self,
        resolver: &DeclarationTypeResolver,
        required: &Type,
        mut visit: impl FnMut(usize) -> bool,
    ) {
        let Some(trait_key) = resolver.trait_head_key(required) else {
            for idx in 0..self.headers.len() {
                if !visit(idx) {
                    return;
                }
            }
            return;
        };
        if let Some(bucket) = self.by_trait.get(&trait_key) {
            for indices in bucket.by_target.values() {
                for &idx in indices {
                    if !visit(idx) {
                        return;
                    }
                }
            }
            for &idx in &bucket.blankets {
                if !visit(idx) {
                    return;
                }
            }
        }
        for &idx in &self.wildcard_traits {
            if !visit(idx) {
                return;
            }
        }
    }
}

impl DeclarationTypeResolver {
    pub(super) fn invalidate_caches(&mut self) {
        self.caches = new_shared_caches();
    }

    pub(super) fn impl_index(&self) -> Option<Arc<ImplIndex>> {
        if let Ok(guard) = self.caches.read()
            && let Some(index) = &guard.impl_index
        {
            return Some(Arc::clone(index));
        }
        let _guard = BuildGuard::try_enter()?;
        let built = Arc::new(ImplIndex::build(self));
        if let Ok(mut guard) = self.caches.write() {
            let slot = guard.impl_index.get_or_insert_with(|| Arc::clone(&built));
            return Some(Arc::clone(slot));
        }
        Some(built)
    }

    pub(super) fn cached_obligation(&self, key: &(Type, Type)) -> Option<TraitObligation> {
        self.caches
            .read()
            .ok()
            .and_then(|guard| guard.obligations.get(key).copied())
    }

    pub(super) fn store_obligation(&self, key: (Type, Type), result: TraitObligation) {
        if let Ok(mut guard) = self.caches.write() {
            guard.obligations.insert(key, result);
        }
    }

    pub(super) fn cached_deref_target(&self, ty: &Type) -> Option<Option<Type>> {
        self.caches
            .read()
            .ok()
            .and_then(|guard| guard.deref_targets.get(ty).cloned())
    }

    pub(super) fn store_deref_target(&self, ty: Type, target: Option<Type>) {
        if let Ok(mut guard) = self.caches.write() {
            guard.deref_targets.insert(ty, target);
        }
    }

    pub(super) fn trait_head_key(&self, ty: &Type) -> Option<String> {
        let name = match ty {
            Type::Named { name, .. } | Type::ConstrainedTrait { name, .. } => name.as_str(),
            _ => return None,
        };
        if !self.is_declared_type(name)
            && let Some(builtin) = crate::standard_library::builtin_trait_name(name)
        {
            return Some(builtin.to_owned());
        }
        Some(name.to_owned())
    }

    pub(super) fn target_head_key(&self, ty: &Type) -> Option<String> {
        match ty {
            Type::Integer(integer) => Some(integer.name().to_owned()),
            Type::Float(float) => Some(float.name().to_owned()),
            Type::Bool => Some("bool".to_owned()),
            Type::Char => Some("char".to_owned()),
            Type::String => Some("string".to_owned()),
            Type::Str => Some("str".to_owned()),
            Type::Unit => Some("()".to_owned()),
            Type::Option(_) => Some("Option".to_owned()),
            Type::Result(_, _) => Some("Result".to_owned()),
            Type::Tuple(_) => Some("#tuple".to_owned()),
            Type::Array { .. } | Type::ArrayParameter { .. } => Some("#array".to_owned()),
            Type::Slice(_) => Some("#slice".to_owned()),
            Type::Reference { .. } => Some("#ref".to_owned()),
            Type::Function { .. } => Some("#fn".to_owned()),
            Type::Named { name, .. } => {
                if !self.is_declared_type(name)
                    && let Some(builtin) = crate::standard_library::builtin_type_name(name)
                {
                    return Some(builtin.to_owned());
                }
                Some(name.clone())
            }
            _ => None,
        }
    }
}
