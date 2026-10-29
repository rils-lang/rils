//! Declared comparison of borrowed native leaves.

use crate::NativeRegistry;
use rils_value::NativeLeafRef;
use std::cmp::Ordering;

pub struct ComparisonRegistration {
    matches: fn(&NativeLeafRef<'_>) -> bool,
    compare: fn(&NativeLeafRef<'_>, &NativeLeafRef<'_>) -> Result<Option<Ordering>, String>,
}

impl ComparisonRegistration {
    pub const fn projected<T: AsRef<U> + 'static, U: PartialOrd + 'static>() -> Self {
        fn matches<T: 'static, U: 'static>(leaf: &NativeLeafRef<'_>) -> bool {
            leaf.is_rust_type::<T>() || leaf.is_rust_type::<U>()
        }
        fn read<T: AsRef<U> + 'static, U: 'static, R>(
            leaf: &NativeLeafRef<'_>,
            callback: impl FnOnce(&U) -> R,
        ) -> Result<R, String> {
            if leaf.is_rust_type::<U>() {
                leaf.with_rust::<U, _>(callback)
            } else {
                leaf.with_rust::<T, _>(|wrapper| callback(wrapper.as_ref()))
            }
        }
        fn compare<T: AsRef<U> + 'static, U: PartialOrd + 'static>(
            left: &NativeLeafRef<'_>,
            right: &NativeLeafRef<'_>,
        ) -> Result<Option<Ordering>, String> {
            read::<T, U, _>(left, |left| {
                read::<T, U, _>(right, |right| left.partial_cmp(right))
            })?
        }
        Self {
            matches: matches::<T, U>,
            compare: compare::<T, U>,
        }
    }

    pub const fn of<T: PartialOrd + 'static>() -> Self {
        fn matches<T: 'static>(leaf: &NativeLeafRef<'_>) -> bool {
            leaf.is_rust_type::<T>()
        }
        fn compare<T: PartialOrd + 'static>(
            left: &NativeLeafRef<'_>,
            right: &NativeLeafRef<'_>,
        ) -> Result<Option<Ordering>, String> {
            left.with_rust::<T, _>(|left| right.with_rust::<T, _>(|right| left.partial_cmp(right)))?
        }
        Self {
            matches: matches::<T>,
            compare: compare::<T>,
        }
    }
}

impl NativeRegistry {
    pub fn partial_compare_leaf(
        &self,
        left: &NativeLeafRef<'_>,
        right: &NativeLeafRef<'_>,
    ) -> Result<Option<Ordering>, String> {
        if left.rils_type() != right.rils_type() {
            return Err(format!(
                "cannot compare {} and {}",
                left.rils_type(),
                right.rils_type()
            ));
        }
        let registration = self
            .comparisons
            .iter()
            .find(|entry| (entry.matches)(left) && (entry.matches)(right))
            .ok_or_else(|| format!("{} has no registered comparison", left.rils_type()))?;
        (registration.compare)(left, right)
    }
}
