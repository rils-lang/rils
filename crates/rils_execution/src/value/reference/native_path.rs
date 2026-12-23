//! Native projections retain the owner, layout, and path instead of a snapshot.

use std::{cell::RefCell, collections::HashSet, rc::Rc};

use rils_value::{
    CompactDynamicObject, DynamicLayout, DynamicPathLease, DynamicPathStep, DynamicProjection,
    DynamicValueMut, DynamicValueRef,
};

use super::{NativeRecordCodec, ReferenceGuards, ReferenceTarget, ReferenceValue, Value};
use crate::environment::AssignError;

thread_local! {
    static REFERENCE_SCANS: RefCell<HashSet<(*const ReferenceValue, u8)>> = RefCell::new(HashSet::new());
}

struct ReferenceScan(*const ReferenceValue, u8);

impl Drop for ReferenceScan {
    fn drop(&mut self) {
        REFERENCE_SCANS.with(|visited| visited.borrow_mut().remove(&(self.0, self.1)));
    }
}

fn enter_scan(reference: &ReferenceValue, operation: u8) -> Result<ReferenceScan, String> {
    let identity = reference as *const ReferenceValue;
    if !REFERENCE_SCANS.with(|visited| {
        let mut visited = visited.borrow_mut();
        visited
            .iter()
            .filter(|(_, kind)| *kind == operation)
            .count()
            < 256
            && visited.insert((identity, operation))
    }) {
        return Err("cyclic reference projection".into());
    }
    Ok(ReferenceScan(identity, operation))
}

pub(super) struct NativePath {
    object: Rc<CompactDynamicObject<Value>>,
    path: Vec<DynamicPathStep>,
    codec: Rc<NativeRecordCodec>,
    _lease: DynamicPathLease,
    owner: Option<Rc<ProjectionOwner>>,
}

struct ProjectionOwner {
    _receiver: Rc<super::super::native_receiver::NativeReceiver>,
    _lease: DynamicPathLease,
}

impl NativePath {
    pub(super) fn new(
        object: CompactDynamicObject<Value>,
        path: Vec<DynamicPathStep>,
        codec: Rc<NativeRecordCodec>,
    ) -> Result<Self, String> {
        Self::from_shared(Rc::new(object), path, codec, None)
    }

    pub(super) fn from_projection(
        projection: DynamicProjection,
        codec: Rc<NativeRecordCodec>,
        owner: Rc<super::super::native_receiver::NativeReceiver>,
    ) -> Result<Self, String> {
        let lease = owner.projection_source_lease()?;
        let owner = Rc::new(ProjectionOwner {
            _receiver: owner,
            _lease: lease,
        });
        let (object, path, lease) = projection.into_parts();
        Ok(Self {
            object: Rc::new(object.rebind_shared::<Value>()?.into_compact()),
            path,
            codec,
            _lease: lease,
            owner: Some(owner),
        })
    }

    fn from_shared(
        object: Rc<CompactDynamicObject<Value>>,
        path: Vec<DynamicPathStep>,
        codec: Rc<NativeRecordCodec>,
        owner: Option<Rc<ProjectionOwner>>,
    ) -> Result<Self, String> {
        let lease = object.with(|value| value.reference_path(&path))??;
        Ok(Self {
            object,
            path,
            codec,
            _lease: lease,
            owner,
        })
    }

    pub(super) fn reborrow(&self) -> Result<Self, String> {
        Self::from_shared(
            self.object.clone(),
            self.path.clone(),
            self.codec.clone(),
            self.owner.clone(),
        )
    }

    pub(super) fn with_view<R>(
        &self,
        callback: impl FnOnce(DynamicValueRef<'_>) -> R,
    ) -> Result<R, String> {
        self.object
            .with(|value| Ok(callback(value.view_path(&self.path)?)))?
    }

    pub(super) fn copy(&self) -> Result<Value, String> {
        let value = self.with_view(|view| view.copy_owned())??;
        let value = self.codec.from_native(value)?;
        if !value.is_copy() {
            return Err("cannot move a non-Copy field through a reference".into());
        }
        Ok(value)
    }

    pub(super) fn write(&self, value: Value) -> Result<(), AssignError> {
        if self
            .with_view(|view| {
                self.codec.any_native_child(
                    view,
                    &mut Value::has_active_references,
                    super::super::record_codec::native::NativeChildState::References,
                )
            })
            .map_err(|_| AssignError::BorrowedTarget)?
            .map_err(|_| AssignError::BorrowedTarget)?
        {
            return Err(AssignError::BorrowedTarget);
        }
        let layout = self
            .with_view(|view| view.layout())
            .map_err(|_| AssignError::Undefined)?
            .map_err(|_| AssignError::Undefined)?;
        let mut codec = self.codec.as_ref().clone().with_owned_conversion();
        let value = codec
            .into_native(value, layout.clone())
            .map_err(|_| AssignError::TypeMismatch(layout.rils_type().clone()))?;
        let previous = self
            .object
            .with_mut(|payload| payload.replace_path_reference(&self.path, value))
            .map_err(|_| AssignError::BorrowedTarget)?
            .map_err(|_| AssignError::BorrowedTarget)?;
        self.with_view(|view| self.codec.commit_view_declarations(&codec, view))
            .map_err(|_| AssignError::BorrowedTarget)?
            .map_err(|_| AssignError::TypeMismatch(layout.rils_type().clone()))?;
        drop(previous);
        Ok(())
    }

    fn project(mut self, step: DynamicPathStep) -> Result<Self, String> {
        self.path.push(step);
        Self::from_shared(self.object, self.path, self.codec, self.owner)
    }

    fn project_steps(mut self, steps: &[DynamicPathStep]) -> Result<Self, String> {
        self.path.extend_from_slice(steps);
        Self::from_shared(self.object, self.path, self.codec, self.owner)
    }
}

impl ReferenceValue {
    pub(crate) fn projection_source_lease(&self) -> Result<DynamicPathLease, String> {
        let path = self
            .native_path()?
            .ok_or("native projection receiver has no storage")?;
        path.object
            .with(|value| value.reference_descendant(&path.path))?
    }

    fn native_path(&self) -> Result<Option<NativePath>, String> {
        let _scan = enter_scan(self, 0)?;
        let path = match &self.target {
            ReferenceTarget::DynamicField(path) => path.reborrow()?,
            ReferenceTarget::DynamicIndexedElement(element) => {
                let mut path = vec![DynamicPathStep::Index(element.index)];
                if let Some(field) = element.field {
                    path.push(DynamicPathStep::Field(field));
                }
                let codec = element.codec.clone().unwrap_or_else(|| {
                    element
                        .sequence
                        .descriptor()
                        .metadata_or_insert_with(|| Rc::new(NativeRecordCodec::default()))
                });
                NativePath::new(element.sequence.clone(), path, codec)?
            }
            _ => {
                return match &self.target {
                    ReferenceTarget::Storage(target) => target
                        .try_borrow_mut()
                        .map_err(|_| "reference target is already accessed".to_owned())?
                        .with_value_mut(Self::retain_native_root),

                    _ => Ok(None),
                };
            }
        };
        Ok(Some(path))
    }

    fn retain_native_root(value: &mut Value) -> Result<Option<NativePath>, String> {
        if let Some(reference) = value.as_reference() {
            return reference.native_path();
        }
        let Value::Dynamic(object) = value else {
            return Ok(None);
        };
        if object.is_inline() {
            let Value::Dynamic(object) =
                std::mem::replace(value, Value::from(crate::value::native_unit()))
            else {
                unreachable!()
            };
            *value = Value::Dynamic(object.into_shared());
        }
        let Value::Dynamic(object) = value else {
            unreachable!()
        };
        let codec = object
            .descriptor()
            .metadata_or_insert_with(|| Rc::new(NativeRecordCodec::default()));
        NativePath::new(object.clone().into_compact(), vec![], codec).map(Some)
    }

    pub(crate) fn with_native_mut<R>(
        &self,
        callback: impl FnOnce(DynamicValueMut<'_>) -> R,
    ) -> Result<R, String> {
        if !self.effective_mutability()? {
            return Err("native receiver requires a mutable reference".into());
        }
        let path = self
            .native_path()?
            .ok_or("receiver has no native storage")?;
        path.object
            .with_mut(|value| Ok(callback(value.view_path_mut(&path.path)?)))?
    }

    pub(crate) fn external_snapshot(&self) -> Result<Option<Value>, String> {
        match &self.target {
            ReferenceTarget::External(external) => external.snapshot().map(Some),
            _ => Ok(None),
        }
    }

    pub fn native_layout(&self) -> Result<Option<Rc<DynamicLayout>>, String> {
        let _scan = enter_scan(self, 1)?;
        if let ReferenceTarget::Storage(target) = &self.target {
            return target
                .try_borrow()
                .map_err(|_| "reference target is already mutably accessed".to_owned())?
                .with_value(Self::native_root_layout);
        }
        if let ReferenceTarget::External(external) = &self.target {
            let value = external.snapshot()?;
            return Self::native_root_layout(&value);
        }
        self.native_path()?
            .map(|path| path.with_view(|view| view.layout())?)
            .transpose()
    }

    pub fn native_codec(&self) -> Result<Option<Rc<NativeRecordCodec>>, String> {
        let _scan = enter_scan(self, 2)?;
        // Declaration lookup must not promote storage or acquire a mutable borrow.
        match &self.target {
            ReferenceTarget::DynamicField(path) => Ok(Some(path.codec.clone())),
            ReferenceTarget::DynamicIndexedElement(element) => {
                Ok(Some(element.codec.clone().unwrap_or_else(|| {
                    element
                        .sequence
                        .descriptor()
                        .metadata_or_insert_with(|| Rc::new(NativeRecordCodec::default()))
                })))
            }
            ReferenceTarget::Storage(target) => target
                .try_borrow()
                .map_err(|_| "reference target is already mutably accessed".to_owned())?
                .with_value(super::super::borrowed::native_codec),
            ReferenceTarget::External(external) => {
                let value = external.snapshot()?;
                super::super::borrowed::native_codec(&value)
            }
            ReferenceTarget::StrSlice { .. } => Ok(None),
        }
    }

    fn native_root_layout(value: &Value) -> Result<Option<Rc<DynamicLayout>>, String> {
        match value {
            __reference_value if __reference_value.as_reference().is_some() => {
                let reference = __reference_value
                    .as_reference()
                    .expect("checked reference handle");
                reference.native_layout()
            }
            Value::Dynamic(object) => Ok(Some(object.descriptor().layout_handle())),

            _ => Ok(None),
        }
    }

    pub fn native_type_definition(&self) -> Result<Option<crate::value::Declaration>, String> {
        let Some(path) = self.native_path()? else {
            return Ok(None);
        };
        let layout = path.with_view(|view| view.layout())??;
        Ok(path.codec.nominal_definition(layout.rils_type()))
    }

    pub fn project_native_field(self: &Rc<Self>, name: &str) -> Result<Option<Self>, String> {
        self.project_native_field_with(|layout| Ok(layout.record_field_index(name)))
    }

    pub fn project_native_field_with(
        self: &Rc<Self>,
        resolve: impl FnOnce(&DynamicLayout) -> Result<Option<usize>, String>,
    ) -> Result<Option<Self>, String> {
        let reference = self.projection_referent()?;
        let Some(path) = reference.native_path()? else {
            return Ok(None);
        };
        let layout = path.with_view(|view| view.layout())??;
        let Some(index) = resolve(&layout)? else {
            return Ok(None);
        };
        let path = path.project(DynamicPathStep::Field(index))?;
        Ok(Some(Self {
            mutable: reference.mutable,
            target: ReferenceTarget::DynamicField(Box::new(path)),
            _guard: Some(ReferenceGuards::single(reference)),
            owns_storage_lease: false,
            slice_view: false,
            slice_range: None,
        }))
    }

    /// Retain the source reference and project only the active enum payload.
    pub fn project_native_variant(self: &Rc<Self>, index: usize) -> Result<Option<Self>, String> {
        self.project_native_step(DynamicPathStep::Variant(index))
    }

    /// Project a checked layout step while retaining the original lexical source.
    pub fn project_native_step(
        self: &Rc<Self>,
        step: DynamicPathStep,
    ) -> Result<Option<Self>, String> {
        let reference = self.projection_referent()?;
        let Some(path) = reference.native_path()? else {
            return Ok(None);
        };
        let path = path.project(step)?;
        Ok(Some(Self {
            mutable: reference.mutable,
            target: ReferenceTarget::DynamicField(Box::new(path)),
            _guard: Some(ReferenceGuards::single(reference)),
            owns_storage_lease: false,
            slice_view: false,
            slice_range: None,
        }))
    }

    /// Project one or more checked layout steps in a single handle while
    /// preserving outer mutability bounds and lexical source guards.
    pub fn project_native_steps(
        self: &Rc<Self>,
        steps: &[DynamicPathStep],
        mutable: bool,
    ) -> Result<Option<Self>, String> {
        self.project_native_steps_with_codec(steps, mutable, None)
    }

    pub fn project_native_steps_with_codec(
        self: &Rc<Self>,
        steps: &[DynamicPathStep],
        mutable: bool,
        codec: Option<Rc<NativeRecordCodec>>,
    ) -> Result<Option<Self>, String> {
        let reference = self.projection_referent()?;
        let Some(mut path) = reference.native_path()? else {
            return Ok(None);
        };
        if let Some(codec) = codec {
            path.codec = codec;
        }
        let path = path.project_steps(steps)?;
        Ok(Some(Self {
            mutable: reference.mutable && mutable,
            target: ReferenceTarget::DynamicField(Box::new(path)),
            _guard: Some(ReferenceGuards::single(reference)),
            owns_storage_lease: false,
            slice_view: false,
            slice_range: None,
        }))
    }

    pub fn project_native_index(self: &Rc<Self>, index: usize) -> Result<Option<Self>, String> {
        self.project_native_index_with_codec(index, None)
    }

    pub(crate) fn project_native_index_with_codec(
        self: &Rc<Self>,
        index: usize,
        codec: Option<Rc<NativeRecordCodec>>,
    ) -> Result<Option<Self>, String> {
        let reference = self.projection_referent()?;
        let Some(mut path) = reference.native_path()? else {
            return Ok(None);
        };
        let layout = path.with_view(|view| view.layout())??;
        if let Some(codec) = codec {
            path.codec = codec;
        }
        let actual_index = if let Some((start, end)) = reference.slice_range {
            let len = end - start;
            if index >= len {
                return Err(format!(
                    "index out of bounds: the len is {len} but the index is {index}"
                ));
            }
            start + index
        } else {
            index
        };
        let step = match layout.rils_type() {
            crate::Type::Array { .. } | crate::Type::Tuple(_) => {
                DynamicPathStep::Field(actual_index)
            }
            crate::Type::Named { .. } if layout.is_sequence() => {
                DynamicPathStep::Index(actual_index)
            }
            _ => return Ok(None),
        };
        let path = path.project(step)?;
        Ok(Some(Self {
            mutable: reference.mutable,
            target: ReferenceTarget::DynamicField(Box::new(path)),
            _guard: Some(ReferenceGuards::single(reference)),
            owns_storage_lease: false,
            slice_view: false,
            slice_range: None,
        }))
    }

    /// Copy a projected value according to both its physical layout and its
    /// Rils Copy rules, without cloning a non-Copy payload.
    pub fn copy_native(&self) -> Result<Option<Value>, String> {
        let mutable = self.effective_mutability()?;
        self.native_path()?
            .map(|path| {
                let value = path.copy()?;
                if !mutable && value.contains_mutable_reference() {
                    return Err(
                        "cannot extract a mutable reference through a shared reference".into(),
                    );
                }
                Ok(value)
            })
            .transpose()
    }
}
