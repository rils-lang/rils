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
    slice_view: bool,
}

pub(crate) struct ReferenceGuards {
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

#[derive(Clone)]
enum StrBacking {
    Static(Rc<str>),
    Reference(Rc<ReferenceValue>),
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
    StrSlice {
        base: StrBacking,
        start: usize,
        end: usize,
    },
}

impl ReferenceValue {
    /// Creates a zero-copy static `&str` slice with no local storage guard.
    pub fn new_static_str(text: impl Into<Rc<str>>) -> Self {
        let text: Rc<str> = text.into();
        let end = text.len();
        Self {
            mutable: false,
            target: ReferenceTarget::StrSlice {
                base: StrBacking::Static(text),
                start: 0,
                end,
            },
            _guard: None,
            owns_storage_lease: false,
            slice_view: false,
        }
    }

    pub fn is_str_slice(&self) -> bool {
        matches!(self.target, ReferenceTarget::StrSlice { .. })
    }

    pub fn is_slice_view(&self) -> bool {
        self.slice_view
    }

    /// Reborrow an array, `Vec`, or slice reference with unsized `[T]` slice identity.
    pub fn coerce_slice(&self, mutable: bool) -> Result<Self, String> {
        let mut sliced = self.reborrow(mutable)?;
        sliced.slice_view = true;
        Ok(sliced)
    }

    pub fn is_static_reference(&self) -> bool {
        (matches!(
            self.target,
            ReferenceTarget::StrSlice {
                base: StrBacking::Static(_),
                ..
            }
        ) || (matches!(self.target, ReferenceTarget::Storage(_))
            && self.slice_view
            && !self.owns_storage_lease))
            && self._guard.is_none()
    }

    /// Borrow UTF-8 text from this reference (whether `&str` or `&string`).
    pub fn with_str<R>(&self, callback: impl FnOnce(&str) -> R) -> Result<R, String> {
        let mut callback = Some(callback);
        let mut out = None;
        self.with_str_dyn(&mut |text| {
            out = Some(callback.take().unwrap()(text));
        })?;
        Ok(out.expect("with_str_dyn invokes callback on Ok"))
    }

    fn with_str_dyn(&self, callback: &mut dyn FnMut(&str)) -> Result<(), String> {
        if let ReferenceTarget::StrSlice { base, start, end } = &self.target {
            return match base {
                StrBacking::Static(text) => {
                    let slice = text
                        .get(*start..*end)
                        .ok_or_else(|| "str slice range is out of bounds".to_owned())?;
                    callback(slice);
                    Ok(())
                }
                StrBacking::Reference(backing) => backing.with_str_dyn(&mut |full| {
                    if let Some(slice) = full.get(*start..*end) {
                        callback(slice);
                    }
                }),
            };
        }
        self.with_borrowed_target(|read| match read {
            super::borrowed::Read::Str(text) => {
                callback(text);
                Ok(())
            }
            super::borrowed::Read::View(view) => view
                .with_rust::<rils_stdlib::stdlib::string::String, _>(|s| callback(s.as_str()))
                .or_else(|_| view.with_rust::<std::string::String, _>(|s| callback(s.as_str())))
                .or_else(|_| {
                    view.with_rust::<rils_stdlib::stdlib::path::PathBuf, _>(|p| {
                        callback(p.as_str_raw())
                    })
                }),
            super::borrowed::Read::Leaf(leaf) => leaf
                .with_rust::<rils_stdlib::stdlib::string::String, _>(|s| callback(s.as_str()))
                .or_else(|_| leaf.with_rust::<std::string::String, _>(|s| callback(s.as_str())))
                .or_else(|_| {
                    leaf.with_rust::<rils_stdlib::stdlib::path::PathBuf, _>(|p| {
                        callback(p.as_str_raw())
                    })
                }),
            super::borrowed::Read::Host(_) => Err("expected string or str reference".into()),
        })?
    }

    /// Create a zero-copy `&str` sub-slice borrowing from this `&str` or `&string` reference.
    pub fn slice_str(self: &Rc<Self>, rel_start: usize, rel_end: usize) -> Result<Self, String> {
        let base_ref = self.projection_referent()?;
        if let ReferenceTarget::StrSlice { base, start, end } = &base_ref.target {
            let len = end - start;
            if rel_start > rel_end || rel_end > len {
                return Err("str slice range is out of bounds".into());
            }
            let new_start = *start + rel_start;
            let new_end = *start + rel_end;
            base_ref.with_str(|text| {
                if text.get(rel_start..rel_end).is_none() {
                    return Err("str slice range does not lie on UTF-8 char boundaries".to_owned());
                }
                Ok(())
            })??;
            return Ok(Self {
                mutable: false,
                target: ReferenceTarget::StrSlice {
                    base: base.clone(),
                    start: new_start,
                    end: new_end,
                },
                _guard: base_ref._guard.clone(),
                owns_storage_lease: false,
                slice_view: false,
            });
        }
        let shared = Rc::new(Self::shared_reborrow(base_ref)?);
        shared.with_str(|text| {
            if text.get(rel_start..rel_end).is_none() {
                return Err("str slice range is out of bounds or not on char boundaries".to_owned());
            }
            Ok(())
        })??;
        Ok(Self {
            mutable: false,
            target: ReferenceTarget::StrSlice {
                base: StrBacking::Reference(shared.clone()),
                start: rel_start,
                end: rel_end,
            },
            _guard: Some(ReferenceGuards::single(shared)),
            owns_storage_lease: false,
            slice_view: false,
        })
    }

    /// Reads the UTF-8 byte sequence from this `&str` or `&string` reference along with a guard
    /// preserving the active borrow lease (or `None` when static).
    pub(crate) fn bytes_and_guard(
        self: &Rc<Self>,
    ) -> Result<(Vec<u8>, Option<Rc<ReferenceGuards>>), String> {
        let base_ref = self.projection_referent()?;
        if let ReferenceTarget::StrSlice { .. } = &base_ref.target {
            let bytes = base_ref.with_str(|text| text.as_bytes().to_vec())?;
            return Ok((bytes, base_ref._guard.clone()));
        }
        let shared = Rc::new(Self::shared_reborrow(base_ref)?);
        let bytes = shared.with_str(|text| text.as_bytes().to_vec())?;
        Ok((bytes, Some(ReferenceGuards::single(shared))))
    }

    /// Wraps a read-only sequence backing value as a `&[T]` slice view tied to `guard`.
    pub(crate) fn new_guarded_slice(value: Value, guard: Option<Rc<ReferenceGuards>>) -> Self {
        let slot = Rc::new(std::cell::RefCell::new(
            crate::environment::StorageSlot::uninitialized(false),
        ));
        slot.borrow_mut().initialize(value);
        let is_static = guard.is_none();
        if !is_static {
            slot.borrow_mut().add_reference();
        }
        Self {
            mutable: false,
            target: ReferenceTarget::Storage(slot),
            _guard: guard,
            owns_storage_lease: !is_static,
            slice_view: true,
        }
    }

    pub fn new_external(external: Rc<dyn ExternalReference>, mutable: bool) -> Self {
        Self {
            mutable,
            target: ReferenceTarget::External(external),
            _guard: None,
            owns_storage_lease: false,
            slice_view: false,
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
            | ReferenceTarget::External(_)
            | ReferenceTarget::StrSlice { .. } => false,
        }
    }

    pub fn new_storage(target: StorageRef, mutable: bool) -> Self {
        target.borrow_mut().add_reference();
        Self {
            mutable,
            target: ReferenceTarget::Storage(target),
            _guard: None,
            owns_storage_lease: true,
            slice_view: false,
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
            slice_view: false,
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
            slice_view: false,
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
            slice_view: false,
        })
    }

    pub fn reborrow(&self, mutable: bool) -> Result<Self, String> {
        if mutable && !self.mutable {
            return Err("cannot mutably borrow through an immutable reference".into());
        }
        match &self.target {
            ReferenceTarget::Storage(target) => {
                if !mutable && !self.owns_storage_lease && self.slice_view && self._guard.is_none()
                {
                    return Ok(Self {
                        mutable: false,
                        target: ReferenceTarget::Storage(target.clone()),
                        _guard: None,
                        owns_storage_lease: false,
                        slice_view: true,
                    });
                }
                let mut reference = Self::new_storage(target.clone(), mutable);
                reference._guard = self._guard.clone();
                reference.slice_view = self.slice_view;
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
                    slice_view: self.slice_view,
                })
            }
            ReferenceTarget::DynamicField(path) => Ok(Self {
                mutable,
                target: ReferenceTarget::DynamicField(Box::new(path.reborrow()?)),
                _guard: self._guard.clone(),
                owns_storage_lease: false,
                slice_view: self.slice_view,
            }),
            ReferenceTarget::External(external) => Ok(Self {
                mutable,
                target: ReferenceTarget::External(external.reborrow(mutable)?),
                _guard: self._guard.clone(),
                owns_storage_lease: false,
                slice_view: self.slice_view,
            }),
            ReferenceTarget::StrSlice { base, start, end } => Ok(Self {
                mutable: false,
                target: ReferenceTarget::StrSlice {
                    base: base.clone(),
                    start: *start,
                    end: *end,
                },
                _guard: self._guard.clone(),
                owns_storage_lease: false,
                slice_view: false,
            }),
        }
    }

    /// Create a shared reborrow while retaining the original storage lease.
    /// This does not require exclusive access to the slot's bookkeeping.
    pub(crate) fn shared_reborrow(reference: Rc<Self>) -> Result<Self, String> {
        if let ReferenceTarget::Storage(target) = &reference.target {
            let slice_view = reference.slice_view;
            return Ok(Self {
                mutable: false,
                target: ReferenceTarget::Storage(target.clone()),
                _guard: Some(ReferenceGuards::single(reference)),
                owns_storage_lease: false,
                slice_view,
            });
        }
        reference.reborrow(false)
    }

    /// Copy the referent without moving it or implicitly invoking Clone.
    /// Non-Copy values must be observed through a borrowed view or cloned explicitly.
    pub fn callable_capability(
        &self,
    ) -> Result<Option<rils_stdlib::stdlib::ops::CallableTraitKind>, String> {
        if let ReferenceTarget::Storage(target) = &self.target {
            return target
                .try_borrow()
                .map_err(|_| "reference target is already mutably accessed".to_owned())?
                .with_value(|value| Ok(value.callable().map(|c| c.capability())));
        }
        if matches!(
            self.target,
            ReferenceTarget::External(_) | ReferenceTarget::StrSlice { .. }
        ) {
            return Ok(None);
        }
        self.with_native_view(|view| {
            view.with_rust::<crate::value::callable::Callable, _>(|callable| callable.capability())
                .ok()
        })
    }

    pub fn read(&self) -> Result<Value, String> {
        if self.slice_view {
            return Err("cannot dereference unsized type `[T]`".into());
        }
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
        if let ReferenceTarget::StrSlice { .. } = &self.target {
            return Err("cannot dereference unsized type `str`".into());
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

    pub(crate) fn with_native_object_mut<T: 'static, R>(
        &self,
        callback: impl FnOnce(&mut T) -> R,
    ) -> Result<Option<R>, String> {
        if !self.effective_mutability()? {
            return Err("native receiver requires a mutable reference".into());
        }
        let ReferenceTarget::Storage(target) = &self.target else {
            return Ok(None);
        };
        target
            .try_borrow()
            .map_err(|_| "reference target is already mutably accessed".to_owned())?
            .with_value(|value| match value {
                Value::Native(object) => object.with_mut(callback).map(Some),
                _ => Ok(None),
            })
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
            super::borrowed::Read::Str(_) => {
                Err("str slice has no sized Rust value reference".into())
            }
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
            ReferenceTarget::StrSlice { .. } => {
                Err("str slice has no composed native layout view".into())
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
            ReferenceTarget::StrSlice { .. } => Err(AssignError::Immutable),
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
            ReferenceTarget::StrSlice { .. } => {}
        }
    }
}
