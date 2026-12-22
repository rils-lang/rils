//! Operations on the original referent, without an intermediate value snapshot.

use std::{cell::RefCell, collections::HashSet, rc::Rc};

use super::{ReferenceGuards, ReferenceTarget, ReferenceValue, Value};

thread_local! {
    static NESTED_CALLS: RefCell<HashSet<*const ReferenceValue>> = RefCell::new(HashSet::new());
}

struct NestedCall(*const ReferenceValue);

impl Drop for NestedCall {
    fn drop(&mut self) {
        NESTED_CALLS.with(|visited| visited.borrow_mut().remove(&self.0));
    }
}

impl ReferenceValue {
    fn with_nested_reference<R>(
        &self,
        operation: impl FnOnce(&ReferenceValue) -> Result<R, String>,
    ) -> Result<Option<R>, String> {
        use super::super::borrowed::Read;
        self.with_borrowed_target(|value| match value {
            Read::View(view) if view.layout()?.is_rust_type::<Rc<ReferenceValue>>() => view
                .with_rust::<Rc<ReferenceValue>, _>(|reference| {
                    self.with_reference_permission(reference, operation)
                        .map(Some)
                })?,
            Read::Leaf(leaf) if leaf.is_rust_type::<Rc<ReferenceValue>>() => {
                leaf.with_rust::<Rc<ReferenceValue>, _>(|reference| {
                    self.with_reference_permission(reference, operation)
                        .map(Some)
                })?
            }
            _ => Ok(None),
        })?
    }

    fn nested_reference(&self) -> Result<Option<Rc<Self>>, String> {
        use super::super::borrowed::Read;
        self.with_borrowed_target(|value| match value {
            Read::View(view) if view.layout()?.is_rust_type::<Rc<ReferenceValue>>() => view
                .with_rust::<Rc<ReferenceValue>, _>(Clone::clone)
                .map(Some),
            Read::Leaf(leaf) if leaf.is_rust_type::<Rc<ReferenceValue>>() => leaf
                .with_rust::<Rc<ReferenceValue>, _>(Clone::clone)
                .map(Some),
            _ => Ok(None),
        })?
    }

    /// Follow a stored reference without gaining permissions from an inner handle.
    pub(super) fn nested_projection_reference(
        self: &Rc<Self>,
    ) -> Result<Option<(Rc<Self>, *const Self)>, String> {
        let nested = self.nested_reference()?;
        nested
            .map(|reference| {
                let identity = Rc::as_ptr(&reference);
                let mutable = self.mutable && reference.mutable;
                let projection = match &reference.target {
                    ReferenceTarget::Storage(target) => Self {
                        mutable,
                        target: ReferenceTarget::Storage(target.clone()),
                        _guard: Some(ReferenceGuards::pair(self.clone(), reference.clone())),
                        owns_storage_lease: false,
                        slice_view: reference.slice_view,
                        slice_range: reference.slice_range,
                    },
                    _ => {
                        let mut projection = reference.reborrow(mutable)?;
                        projection._guard =
                            Some(ReferenceGuards::pair(self.clone(), reference.clone()));
                        projection
                    }
                };
                Ok((Rc::new(projection), identity))
            })
            .transpose()
    }

    pub(super) fn effective_mutability(&self) -> Result<bool, String> {
        let mut mutable = self.mutable;
        let mut next = self.nested_reference()?;
        let mut visited = std::collections::HashSet::new();
        while let Some(reference) = next {
            if visited.len() >= 256 {
                return Err("reference projection is too deep".into());
            }
            if !visited.insert(Rc::as_ptr(&reference)) {
                return Err("cyclic reference projection".into());
            }
            mutable &= reference.mutable;
            next = reference.nested_reference()?;
        }
        Ok(mutable)
    }

    /// Resolve stored reference handles while retaining the outer access permissions.
    pub fn projection_referent(self: &Rc<Self>) -> Result<Rc<Self>, String> {
        let mut reference = self.clone();
        let mut visited = std::collections::HashSet::new();
        while let Some((nested, identity)) = reference.nested_projection_reference()? {
            if visited.len() >= 256 {
                return Err("reference projection is too deep".into());
            }
            if !visited.insert(identity) {
                return Err("cyclic reference projection".into());
            }
            reference = nested;
        }
        Ok(reference)
    }

    /// Follow one stored reference, retaining both access permissions and sources.
    pub fn projection_next(self: &Rc<Self>) -> Result<Option<Rc<Self>>, String> {
        self.projection_referent()?;
        self.nested_projection_reference()
            .map(|nested| nested.map(|(reference, _)| reference))
    }

    fn with_reference_permission<R>(
        &self,
        reference: &ReferenceValue,
        operation: impl FnOnce(&ReferenceValue) -> Result<R, String>,
    ) -> Result<R, String> {
        let identity = reference as *const ReferenceValue;
        if !NESTED_CALLS.with(|visited| {
            let mut visited = visited.borrow_mut();
            visited.len() < 256 && visited.insert(identity)
        }) {
            return Err("cyclic reference operation".into());
        }
        let _call = NestedCall(identity);
        if !self.mutable && reference.mutable {
            operation(&reference.reborrow(false)?)
        } else {
            operation(reference)
        }
    }

    pub(crate) fn has_native_method(&self, symbol: &str) -> Result<bool, String> {
        if let ReferenceTarget::Storage(target) = &self.target {
            return target
                .try_borrow()
                .map_err(|_| "reference target is already mutably accessed".to_owned())?
                .with_value(|value| super::super::native_ops::has_method(value, symbol));
        }
        if let ReferenceTarget::External(external) = &self.target {
            let value = external.snapshot()?;
            return super::super::native_ops::has_method(&value, symbol);
        }
        if let Some(result) =
            self.with_nested_reference(|reference| reference.has_native_method(symbol))?
        {
            return Ok(result);
        }
        let Some(codec) = self.native_codec()? else {
            return Ok(false);
        };
        let Some(layout) = self.native_layout()? else {
            return Ok(false);
        };
        Ok(codec
            .registered_type(&layout)?
            .is_some_and(|descriptor| descriptor.has_method(symbol)))
    }

    pub(crate) fn native_object(&self) -> Result<Option<crate::value::NativeObject>, String> {
        if let ReferenceTarget::Storage(target) = &self.target {
            return target
                .try_borrow()
                .map_err(|_| "reference target is already mutably accessed".to_owned())?
                .with_value(|value| {
                    if let Some(reference) = value.as_reference() {
                        return self
                            .with_reference_permission(&reference, ReferenceValue::native_object);
                    }
                    Ok(match value {
                        Value::Native(object) => Some(object.clone()),
                        _ => None,
                    })
                });
        }
        if let ReferenceTarget::External(external) = &self.target {
            let value = external.snapshot()?;
            if let Some(reference) = value.as_reference() {
                return self.with_reference_permission(&reference, ReferenceValue::native_object);
            }
            return Ok(match value {
                Value::Native(object) => Some(object),
                _ => None,
            });
        }
        if let Some(result) = self.with_nested_reference(ReferenceValue::native_object)? {
            return Ok(result);
        }
        if matches!(
            &self.target,
            ReferenceTarget::DynamicField(_) | ReferenceTarget::DynamicIndexedElement(_)
        ) {
            return self.with_native_view(|view| {
                view.with_rust::<crate::value::NativeObject, _>(Clone::clone)
                    .ok()
            });
        }
        Ok(None)
    }

    pub(crate) fn call_native(&self, symbol: &str, arguments: &[Value]) -> Result<Value, String> {
        if let ReferenceTarget::Storage(target) = &self.target {
            let result = target
                .try_borrow()
                .map_err(|_| "reference target is already mutably accessed".to_owned())?
                .with_value(|value| {
                    if let Some(reference) = value.as_reference() {
                        return self
                            .with_reference_permission(&reference, |reference| {
                                reference.call_native(symbol, arguments)
                            })
                            .map(Some);
                    }
                    let Value::Native(object) = value else {
                        return Ok(None);
                    };
                    object
                        .call(symbol, arguments)
                        .ok_or_else(|| format!("native receiver does not implement {symbol}"))?
                        .map(Some)
                })?;
            if let Some(result) = result {
                return Ok(result);
            }
        }
        if let ReferenceTarget::External(external) = &self.target {
            let value = external.snapshot()?;
            if let Some(reference) = value.as_reference() {
                return self.with_reference_permission(&reference, |reference| {
                    reference.call_native(symbol, arguments)
                });
            }
            if let Value::Native(object) = value {
                return object
                    .call(symbol, arguments)
                    .ok_or_else(|| format!("native receiver does not implement {symbol}"))?;
            }
        }
        if let Some(result) =
            self.with_nested_reference(|reference| reference.call_native(symbol, arguments))?
        {
            return Ok(result);
        }
        let codec = self.native_codec()?.unwrap_or_default();
        let descriptor = self
            .with_native_view(|view| codec.registered_type(view.layout()?.as_ref()))??
            .ok_or("native receiver has no registered method table")?;
        let result = if self.mutable {
            self.with_native_mut(|view| descriptor.call_view_mut(view, symbol, arguments))?
        } else {
            self.with_native_view(|view| descriptor.call_view(view, symbol, arguments))?
        };
        result.ok_or_else(|| format!("native receiver does not implement {symbol}"))?
    }

    pub(crate) fn clone_referent(&self) -> Result<Value, String> {
        if matches!(&self.target, ReferenceTarget::StrSlice { .. }) {
            return Ok(Value::from_reference(Rc::new(self.reborrow(false)?)));
        }
        if let ReferenceTarget::Storage(target) = &self.target {
            let cloned = target
                .try_borrow()
                .map_err(|_| "reference target is already mutably accessed".to_owned())?
                .with_value(Value::clone_owned)?;
            return self.check_shared_read(cloned);
        }
        if let ReferenceTarget::External(external) = &self.target {
            return external.clone_value(self.mutable);
        }
        let codec = self.native_codec()?.unwrap_or_default();
        let cloned = self.with_native_view(|view| codec.clone_view(view))??;
        self.check_shared_read(codec.from_native(cloned)?)
    }
}
