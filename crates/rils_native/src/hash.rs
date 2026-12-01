//! Hash primitive native leaves using the implementations registered by declarations.
use crate::NativeRegistry;
use rils_value::NativeLeafRef;
use std::hash::{Hash, Hasher};

pub struct HashRegistration {
    matches: fn(&NativeLeafRef<'_>) -> bool,
    hash: fn(&NativeLeafRef<'_>, &mut dyn Hasher) -> Result<(), String>,
}

impl HashRegistration {
    pub const fn of<T: Hash + 'static>() -> Self {
        Self {
            matches: |leaf| leaf.is_rust_type::<T>(),
            hash: |leaf, mut state| leaf.with_rust::<T, _>(|value| value.hash(&mut state)),
        }
    }

    pub const fn projected<T: AsRef<U> + 'static, U: Hash + 'static>() -> Self {
        Self {
            matches: |leaf| leaf.is_rust_type::<T>() || leaf.is_rust_type::<U>(),
            hash: |leaf, mut state| {
                if leaf.is_rust_type::<U>() {
                    leaf.with_rust::<U, _>(|value| value.hash(&mut state))
                } else {
                    leaf.with_rust::<T, _>(|value| value.as_ref().hash(&mut state))
                }
            },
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
            .find(|entry| (entry.matches)(leaf))
            .ok_or_else(|| format!("{} has no registered native hash", leaf.rils_type()))?;
        (registration.hash)(leaf, state)
    }
}
