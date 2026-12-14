//! Hash primitive native leaves using the implementations registered by declarations.
use crate::NativeRegistry;
use rils_syntax::Type;
use rils_value::NativeLeafRef;
use std::hash::{Hash, Hasher};

type LeafHashFn = fn(&NativeLeafRef<'_>, &mut dyn Hasher) -> Result<(), String>;

pub struct HashRegistration {
    matches: Option<fn(&NativeLeafRef<'_>) -> bool>,
    hash: Option<LeafHashFn>,
    variant_matches: Option<fn(&Type) -> bool>,
}

impl HashRegistration {
    pub const fn of<T: Hash + 'static>() -> Self {
        Self {
            matches: Some(|leaf| leaf.is_rust_type::<T>()),
            hash: Some(|leaf, mut state| leaf.with_rust::<T, _>(|value| value.hash(&mut state))),
            variant_matches: None,
        }
    }

    pub const fn projected<T: AsRef<U> + 'static, U: Hash + 'static>() -> Self {
        Self {
            matches: Some(|leaf| leaf.is_rust_type::<T>() || leaf.is_rust_type::<U>()),
            hash: Some(|leaf, mut state| {
                if leaf.is_rust_type::<U>() {
                    leaf.with_rust::<U, _>(|value| value.hash(&mut state))
                } else {
                    leaf.with_rust::<T, _>(|value| value.as_ref().hash(&mut state))
                }
            }),
            variant_matches: None,
        }
    }

    pub const fn variant(matches_type: fn(&Type) -> bool) -> Self {
        Self {
            matches: None,
            hash: None,
            variant_matches: Some(matches_type),
        }
    }
}

impl NativeRegistry {
    pub fn hash_leaf(
        &self,
        leaf: &NativeLeafRef<'_>,
        state: &mut dyn Hasher,
    ) -> Result<(), String> {
        let registration = self
            .hashes
            .iter()
            .find(|entry| entry.matches.is_some_and(|matches| matches(leaf)))
            .ok_or_else(|| format!("{} has no registered native hash", leaf.rils_type()))?;
        let hash = registration
            .hash
            .ok_or_else(|| format!("{} has no registered native hash", leaf.rils_type()))?;
        hash(leaf, state)
    }

    pub fn hashes_variant(&self, ty: &Type) -> bool {
        self.hashes
            .iter()
            .any(|entry| entry.variant_matches.is_some_and(|matches| matches(ty)))
    }
}
