use std::rc::Rc;

use rils_value::{CompactDynamicObject, DynamicProjection, DynamicValueRef, SequenceItemLease};

use crate::environment::{AssignError, EnvironmentRef, StorageRef};

use super::record_codec::NativeRecordCodec;

#[path = "reference/external.rs"]
mod external;
#[path = "reference/host_view.rs"]
mod host_view;
#[path = "reference/inspection.rs"]
mod inspection;
#[path = "reference/native_path.rs"]
mod native_path;
#[path = "reference/operations.rs"]
mod operations;
#[path = "reference/value.rs"]
mod value;
use super::{DynamicObject, EnumType, StructType, Value};
pub use external::ExternalReference;
use native_path::NativePath;

pub struct ReferenceValue {
    pub mutable: bool,
    target: ReferenceTarget,
    _guard: Option<Rc<ReferenceGuards>>,
    owns_storage_lease: bool,
}

struct ReferenceGuards {
    outer: Rc<ReferenceValue>,
    inner: Option<Rc<ReferenceValue>>,
}

impl ReferenceGuards {
    fn single(outer: Rc<ReferenceValue>) -> Rc<Self> {
        Rc::new(Self { outer, inner: None })
    }

    fn pair(outer: Rc<ReferenceValue>, inner: Rc<ReferenceValue>) -> Rc<Self> {
        Rc::new(Self {
            outer,
            inner: Some(inner),
        })
    }
}

enum ReferenceTarget {
    Storage(StorageRef),
    DynamicIndexedElement {
        sequence: CompactDynamicObject<Value>,
        index: usize,
        field: Option<usize>,
        _lease: SequenceItemLease,
        codec: Option<Rc<NativeRecordCodec>>,
    },
    DynamicField(Box<NativePath>),
    External(Rc<dyn ExternalReference>),
}

impl ReferenceValue {
    pub fn new_external(external: Rc<dyn ExternalReference>, mutable: bool) -> Self {
        Self {
            mutable,
            target: ReferenceTarget::External(external),
            _guard: None,
            owns_storage_lease: false,
        }
    }

    pub fn as_external(&self) -> Option<&Rc<dyn ExternalReference>> {
        match &self.target {
            ReferenceTarget::External(external) => Some(external),
            _ => None,
        }
    }

    pub fn external_frame_depth(&self) -> Option<u16> {
        self.as_external().map(|ext| ext.frame_depth())
    }

    pub fn is_local_to(&self, environment: &EnvironmentRef) -> bool {
        self._guard.as_ref().is_some_and(|guard| {
            guard.outer.is_local_to(environment)
                || guard
                    .inner
                    .as_ref()
                    .is_some_and(|inner| inner.is_local_to(environment))
        }) || match &self.target {
            ReferenceTarget::Storage(target) => environment.borrow().owns_storage(target),
            ReferenceTarget::DynamicIndexedElement { .. }
            | ReferenceTarget::DynamicField(_)
            | ReferenceTarget::External(_) => false,
        }
    }

    pub fn new_storage(target: StorageRef, mutable: bool) -> Self {
        target.borrow_mut().add_reference();
        Self {
            mutable,
            target: ReferenceTarget::Storage(target),
            _guard: None,
            owns_storage_lease: true,
        }
    }

    /// A Rils reference stores an index and a lease, never a Rust reference
    /// into the dynamic sequence. Each access borrows the payload briefly.
    pub fn new_guarded_dynamic_indexed_element(
        sequence: DynamicObject,
        index: usize,
        mutable: bool,
        guard: Option<Rc<ReferenceValue>>,
    ) -> Result<Self, String> {
        Self::new_guarded_dynamic_indexed_field(sequence, index, None, mutable, guard)
    }

    pub fn new_guarded_dynamic_indexed_element_with_codec(
        sequence: DynamicObject,
        index: usize,
        mutable: bool,
        guard: Option<Rc<ReferenceValue>>,
        codec: Option<Rc<NativeRecordCodec>>,
    ) -> Result<Self, String> {
        Self::new_guarded_dynamic_indexed_field_with_codec(
            sequence, index, None, mutable, guard, codec,
        )
    }

    pub fn new_guarded_dynamic_indexed_field(
        sequence: DynamicObject,
        index: usize,
        field: Option<usize>,
        mutable: bool,
        guard: Option<Rc<ReferenceValue>>,
    ) -> Result<Self, String> {
        Self::new_guarded_dynamic_indexed_field_with_codec(
            sequence, index, field, mutable, guard, None,
        )
    }

    pub fn new_guarded_dynamic_indexed_field_with_codec(
        sequence: DynamicObject,
        index: usize,
        field: Option<usize>,
        mutable: bool,
        guard: Option<Rc<ReferenceValue>>,
        codec: Option<Rc<NativeRecordCodec>>,
    ) -> Result<Self, String> {
        sequence.descriptor().layout().sequence_item()?;
        if let Some(field) = field {
            sequence.with(|value| {
                value.with_sequence_item(index, |item| item.field(field).map(|_| ()))
            })???;
        }
        let ledger = sequence.with(|value| value.sequence_borrows())??;
        let lease = ledger.reference(index)?;
        Ok(Self {
            mutable,
            target: ReferenceTarget::DynamicIndexedElement {
                sequence: sequence.into_compact(),
                index,
                field,
                _lease: lease,
                codec,
            },
            _guard: guard.map(ReferenceGuards::single),
            owns_storage_lease: false,
        })
    }

    /// Attach a declaration-generated projection to its original lexical owner.
    pub(crate) fn new_native_projection(
        projection: DynamicProjection,
        mutable: bool,
        owner: Rc<super::native_receiver::NativeReceiver>,
        codec: Rc<NativeRecordCodec>,
    ) -> Result<Self, String> {
        if projection.is_mutable() != mutable {
            return Err("native projection mutability differs from its reference".into());
        }
        let guard = owner.reference_guard();
        let path = NativePath::from_projection(projection, codec, owner)?;
        Ok(Self {
            mutable,
            target: ReferenceTarget::DynamicField(Box::new(path)),
            _guard: guard.map(ReferenceGuards::single),
            owns_storage_lease: false,
        })
    }

    pub fn new_dynamic_field(
        object: DynamicObject,
        field: usize,
        mutable: bool,
        guard: Option<Rc<ReferenceValue>>,
        structs: Vec<Rc<StructType>>,
        enums: Vec<Rc<EnumType>>,
    ) -> Result<Self, String> {
        let codec = object
            .descriptor()
            .metadata::<NativeRecordCodec>()
            .unwrap_or_else(|| Rc::new(NativeRecordCodec::with_definitions(&structs, &enums)));
        Self::new_native_path(
            object,
            vec![rils_value::DynamicPathStep::Field(field)],
            mutable,
            guard,
            codec,
        )
    }

    pub(super) fn new_native_path(
        object: DynamicObject,
        steps: Vec<rils_value::DynamicPathStep>,
        mutable: bool,
        guard: Option<Rc<ReferenceValue>>,
        codec: Rc<NativeRecordCodec>,
    ) -> Result<Self, String> {
        let path = NativePath::new(object.into_compact(), steps, codec)?;
        Ok(Self {
            mutable,
            target: ReferenceTarget::DynamicField(Box::new(path)),
            _guard: guard.map(ReferenceGuards::single),
            owns_storage_lease: false,
        })
    }

    pub fn reborrow(&self, mutable: bool) -> Result<Self, String> {
        if mutable && !self.mutable {
            return Err("cannot mutably borrow through an immutable reference".into());
        }
        match &self.target {
            ReferenceTarget::Storage(target) => {
                let mut reference = Self::new_storage(target.clone(), mutable);
                reference._guard = self._guard.clone();
                Ok(reference)
            }

            ReferenceTarget::DynamicIndexedElement {
                sequence,
                index,
                field,
                codec,
                ..
            } => {
                let ledger = sequence.with(|value| value.sequence_borrows())??;
                let lease = ledger.reference(*index)?;
                Ok(Self {
                    mutable,
                    target: ReferenceTarget::DynamicIndexedElement {
                        sequence: sequence.clone(),
                        index: *index,
                        field: *field,
                        _lease: lease,
                        codec: codec.clone(),
                    },
                    _guard: self._guard.clone(),
                    owns_storage_lease: false,
                })
            }
            ReferenceTarget::DynamicField(path) => Ok(Self {
                mutable,
                target: ReferenceTarget::DynamicField(Box::new(path.reborrow()?)),
                _guard: self._guard.clone(),
                owns_storage_lease: false,
            }),
            ReferenceTarget::External(external) => Ok(Self {
                mutable,
                target: ReferenceTarget::External(external.reborrow(mutable)?),
                _guard: self._guard.clone(),
                owns_storage_lease: false,
            }),
        }
    }

    /// Create a shared reborrow while retaining the original storage lease.
    /// This does not require exclusive access to the slot's bookkeeping.
    pub(crate) fn shared_reborrow(reference: Rc<Self>) -> Result<Self, String> {
        if let ReferenceTarget::Storage(target) = &reference.target {
            return Ok(Self {
                mutable: false,
                target: ReferenceTarget::Storage(target.clone()),
                _guard: Some(ReferenceGuards::single(reference)),
                owns_storage_lease: false,
            });
        }
        reference.reborrow(false)
    }

    /// Copy the referent without moving it or implicitly invoking Clone.
    /// Non-Copy values must be observed through a borrowed view or cloned explicitly.
    pub fn read(&self) -> Result<Value, String> {
        if let ReferenceTarget::Storage(target) = &self.target {
            return target
                .try_borrow()
                .map_err(|_| "reference target is already mutably accessed".to_owned())?
                .with_value(|value| {
                    if !value.is_copy() {
                        return Err("cannot move a non-Copy value out of a reference".into());
                    }
                    let copied = value.clone_owned()?;
                    self.check_shared_read(copied)
                });
        }
        if let ReferenceTarget::External(external) = &self.target {
            return external.read_copy(self.mutable);
        }
        let codec = self.native_codec()?.unwrap_or_default();
        let copied = self.with_native_view(|view| view.copy_owned())??;
        let value = codec.from_native(copied)?;
        if !value.is_copy() {
            return Err("cannot move a non-Copy value out of a reference".into());
        }
        self.check_shared_read(value)
    }

    fn check_shared_read(&self, value: Value) -> Result<Value, String> {
        if !self.mutable && value.contains_mutable_reference() {
            return Err("cannot extract a mutable reference through a shared reference".into());
        }
        Ok(value)
    }

    pub(crate) fn with_rust<T: 'static, R>(
        &self,
        callback: impl FnOnce(&T) -> R,
    ) -> Result<R, String> {
        self.with_rust_inner(
            callback,
            &mut std::collections::HashSet::from([self as *const Self]),
        )
    }

    fn with_rust_inner<T: 'static, R>(
        &self,
        callback: impl FnOnce(&T) -> R,
        visited: &mut std::collections::HashSet<*const ReferenceValue>,
    ) -> Result<R, String> {
        self.with_borrowed_target(|value| match value {
            super::borrowed::Read::View(view)
                if view.layout()?.is_rust_type::<Rc<ReferenceValue>>() =>
            {
                view.with_rust::<Rc<ReferenceValue>, _>(|reference| {
                    if visited.len() >= 256 || !visited.insert(Rc::as_ptr(reference)) {
                        return Err("cyclic or excessively deep reference projection".to_owned());
                    }
                    reference.with_rust_inner(callback, visited)
                })?
            }
            super::borrowed::Read::Leaf(leaf) if leaf.is_rust_type::<Rc<ReferenceValue>>() => leaf
                .with_rust::<Rc<ReferenceValue>, _>(|reference| {
                    if visited.len() >= 256 || !visited.insert(Rc::as_ptr(reference)) {
                        return Err("cyclic or excessively deep reference projection".to_owned());
                    }
                    reference.with_rust_inner(callback, visited)
                })?,
            super::borrowed::Read::View(view) => view.with_rust(callback),
            super::borrowed::Read::Leaf(leaf) => leaf.with_rust(callback),
            super::borrowed::Read::Host(object) => Err(format!(
                "host object {} has no registered Rust borrow view",
                object.type_definition.name
            )),
        })?
    }

    pub(crate) fn with_native_view<R>(
        &self,
        callback: impl FnOnce(DynamicValueRef<'_>) -> R,
    ) -> Result<R, String> {
        let mut callback = Some(callback);
        let mut output = None;
        self.with_native_view_erased(&mut |view| {
            output = Some(callback.take().expect("called once")(view));
        })?;
        Ok(output.expect("native view callback was called"))
    }

    fn with_native_view_erased(
        &self,
        callback: &mut dyn FnMut(DynamicValueRef<'_>),
    ) -> Result<(), String> {
        match &self.target {
            ReferenceTarget::Storage(target) => target
                .borrow()
                .with_value(|value| crate::host_value::with_native_value(value, callback)),

            ReferenceTarget::DynamicIndexedElement {
                sequence,
                index,
                field,
                ..
            } => sequence.with(|value| {
                value.with_sequence_item(*index, |item| {
                    callback(match field {
                        Some(field) => item.field(*field)?,
                        None => item,
                    });
                    Ok(())
                })
            })??,
            ReferenceTarget::DynamicField(path) => path.with_view(callback),
            ReferenceTarget::External(external) => {
                let value = external.snapshot()?;
                crate::host_value::with_native_value(&value, callback)
            }
        }
    }

    pub fn write(&self, value: Value) -> Result<(), AssignError> {
        if !self.mutable {
            return Err(AssignError::Immutable);
        }
        match &self.target {
            ReferenceTarget::Storage(target) => target.borrow_mut().assign_through_reference(value),

            ReferenceTarget::DynamicIndexedElement {
                sequence,
                index,
                field,
                ..
            } => {
                if field.is_some() {
                    return Err(AssignError::Immutable);
                }
                let layout = sequence
                    .descriptor()
                    .layout()
                    .sequence_item()
                    .map_err(|_| AssignError::BorrowedTarget)?;
                if !layout.rils_type().accepts(&value) {
                    return Err(AssignError::TypeMismatch(layout.rils_type().clone()));
                }
                let item = super::record_codec::into_native(value, layout.clone())
                    .map_err(|_| AssignError::TypeMismatch(layout.rils_type().clone()))?;
                sequence
                    .with_mut(|payload| payload.replace_sequence_item(*index, item))
                    .map_err(|_| AssignError::BorrowedTarget)?
                    .map_err(|_| AssignError::BorrowedTarget)?;
                Ok(())
            }
            ReferenceTarget::DynamicField(path) => path.write(value),
            ReferenceTarget::External(external) => external.write(value),
        }
    }
}

impl Drop for ReferenceValue {
    fn drop(&mut self) {
        match &self.target {
            ReferenceTarget::Storage(target) if self.owns_storage_lease => {
                target.borrow_mut().remove_reference()
            }
            ReferenceTarget::Storage(_) => {}

            ReferenceTarget::DynamicIndexedElement { .. } => {}
            ReferenceTarget::DynamicField(_) => {}
            ReferenceTarget::External(_) => {}
        }
    }
}
