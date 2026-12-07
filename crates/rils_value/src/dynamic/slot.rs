//! Stable single-value storage and owned lexical projections.

use std::rc::Rc;

use super::{
    DynamicObject, DynamicPathLease, DynamicPathStep, DynamicType, DynamicValue, DynamicValueRef,
};

/// One stable place whose contents can be replaced without moving its leases.
/// Rust borrows last only for an operation; lexical leases may coexist.
pub struct DynamicSlot {
    owner: DynamicObject<()>,
}

impl DynamicSlot {
    pub fn new(value: DynamicValue) -> Result<Self, String> {
        if value.has_active_references()? {
            return Err("cannot transfer a referenced native value into a slot".into());
        }
        let descriptor = Rc::new(DynamicType::new(value.layout_handle()));
        Ok(Self {
            owner: DynamicObject::new_shared(descriptor, value)?,
        })
    }

    /// Read the current contents without retaining a Rust borrow or copying T.
    pub fn with<R>(&self, callback: impl FnOnce(DynamicValueRef<'_>) -> R) -> Result<R, String> {
        self.owner.with(|value| callback(value.view()))
    }

    /// Apply the declared Copy policy; non-Copy contents are never cloned.
    pub fn copy(&self) -> Result<DynamicValue, String> {
        self.with(|value| value.copy_owned())?
    }

    /// Replace an owned place. Any lease to it or its children rejects the write.
    pub fn replace(&self, value: DynamicValue) -> Result<DynamicValue, String> {
        self.owner
            .with_mut(|current| current.replace_path_owned(&[], value))??
            .ok_or_else(|| "native slot was moved".into())
    }

    /// Retain a lexical reference independently of short Rust access guards.
    pub fn project(&self, mutable: bool) -> Result<DynamicProjection, String> {
        DynamicProjection::new(self.owner.clone(), Vec::new(), mutable)
    }

    /// Consume the slot and return its owned value when no lexical projection is active.
    pub fn into_inner(self) -> Result<DynamicValue, String> {
        let value = self.owner.into_value().map_err(|failure| failure.1)?;
        if value.has_active_references()? {
            return Err("cannot move a referenced native value out of a slot".into());
        }
        Ok(value)
    }
}

/// An owned projection keeps both the stable owner and its lexical lease alive.
/// Mutability is a capability for the receiving runtime, not a Rust exclusivity
/// promise: multiple mutable projections to the same place are permitted.
pub struct DynamicProjection {
    owner: DynamicObject<()>,
    path: Vec<DynamicPathStep>,
    lease: DynamicPathLease,
    mutable: bool,
}

impl DynamicProjection {
    pub fn new(
        owner: DynamicObject<()>,
        path: Vec<DynamicPathStep>,
        mutable: bool,
    ) -> Result<Self, String> {
        let owner = owner.into_shared();
        let lease = owner.with(|value| value.reference_path(&path))??;
        Ok(Self {
            owner,
            path,
            lease,
            mutable,
        })
    }

    pub fn is_mutable(&self) -> bool {
        self.mutable
    }

    /// Transfer the checked place and lease to a runtime reference wrapper.
    /// That wrapper must retain the lease and enforce `is_mutable()` before
    /// exposing writes; splitting these parts does not extend a Rils scope.
    pub fn into_parts(self) -> (DynamicObject<()>, Vec<DynamicPathStep>, DynamicPathLease) {
        (self.owner, self.path, self.lease)
    }
}
