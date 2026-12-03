//! Native user instances and owner projections, independent of either backend.

use std::rc::Rc;

use rils_value::{DynamicPathStep, DynamicType, DynamicValue, DynamicValueRef};

use super::{DynamicObject, ReferenceValue, Value, record_codec::NativeRecordCodec};

mod enumeration;
mod record;
pub(crate) use enumeration::validate_layout as validate_enum_layout;
pub use enumeration::{NativeEnumVariant, bind_variant_field, borrow_variant_field, enum_variant};
pub use record::{bind_field, borrow_field, record_definition, record_field_names};

pub(crate) fn check_borrowable(view: &DynamicValueRef<'_>) -> Result<(), String> {
    if view.is_partially_moved()? {
        return Err("cannot reference a partially moved native value".into());
    }
    Ok(())
}

/// Retain declaration identities alongside bytes, without reconstructing
/// legacy field slots. Copy instances still need a stable
/// owner so lexical references observe later field writes.
pub fn from_native(value: DynamicValue, codec: Rc<NativeRecordCodec>) -> Result<Value, String> {
    let descriptor = Rc::new(DynamicType::new(value.layout_handle()).register_metadata(codec));
    with_descriptor(descriptor, value).map(Value::Dynamic)
}

pub(super) fn with_descriptor(
    descriptor: Rc<DynamicType<Value>>,
    value: DynamicValue,
) -> Result<DynamicObject, String> {
    let nominal = descriptor
        .metadata::<NativeRecordCodec>()
        .is_some_and(|codec| {
            codec
                .nominal_definition(descriptor.layout().rils_type())
                .is_some()
        });
    // Standalone indexed aggregates expose independently mutable fields just
    // like user records. Keep their owner stable across place lookups and Copy
    // handles; copying the value still creates an independent payload.
    let indexed = matches!(
        descriptor.layout().rils_type(),
        crate::Type::Tuple(_) | crate::Type::Array { .. }
    );
    if nominal || indexed {
        DynamicObject::new_shared(descriptor, value)
    } else {
        DynamicObject::new(descriptor, value)
    }
}

pub fn definition(object: &DynamicObject) -> Option<crate::value::Declaration> {
    object
        .descriptor()
        .metadata::<NativeRecordCodec>()?
        .nominal_definition(object.descriptor().layout().rils_type())
}

/// Resolve method and trait metadata without reading or cloning the payload.
pub fn value_definition(value: &Value) -> Result<Option<crate::value::Declaration>, String> {
    match value {
        __reference_value if __reference_value.as_reference().is_some() => {
            let reference = __reference_value
                .as_reference()
                .expect("checked reference handle");
            reference.native_type_definition()
        }
        Value::Dynamic(object) => Ok(definition(object)),

        _ => Ok(None),
    }
}

fn expose(value: DynamicValue, codec: Rc<NativeRecordCodec>) -> Result<Value, String> {
    if value.descriptor().is_rust_value() {
        return codec.from_native(value);
    }
    if matches!(
        codec.nominal_definition(value.descriptor().rils_type()),
        Some(crate::value::Declaration::StructType(_) | crate::value::Declaration::EnumType(_))
    ) || matches!(
        value.descriptor().rils_type(),
        crate::Type::Option(_)
            | crate::Type::Result(_, _)
            | crate::Type::Tuple(_)
            | crate::Type::Array { .. }
    ) {
        from_native(value, codec)
    } else {
        codec.from_native(value)
    }
}

/// An owner place carries a checked path, but does not acquire a lexical
/// reference. Moving one field therefore cannot block itself with a lease.
/// Callers enforce source mutability; borrow() adds the actual lexical lease.
#[derive(Clone)]
pub struct NativeInstancePlace {
    object: DynamicObject,
    path: Vec<DynamicPathStep>,
    codec: Rc<NativeRecordCodec>,
}

impl NativeInstancePlace {
    pub fn new(object: DynamicObject) -> Result<Self, String> {
        if object.is_inline() {
            return Err("native owner place requires shared storage".into());
        }
        let codec = object
            .descriptor()
            .metadata::<NativeRecordCodec>()
            .ok_or("native instance has no declaration context")?;
        Self::with_codec(object, codec)
    }

    pub(super) fn with_codec(
        object: DynamicObject,
        codec: Rc<NativeRecordCodec>,
    ) -> Result<Self, String> {
        if object.is_inline() {
            return Err("native owner place requires shared storage".into());
        }
        Ok(Self {
            object,
            path: vec![],
            codec,
        })
    }

    pub fn with_view<R>(
        &self,
        callback: impl FnOnce(DynamicValueRef<'_>) -> R,
    ) -> Result<R, String> {
        self.object
            .with(|value| Ok(callback(value.view_path(&self.path)?)))?
    }

    pub fn field(&self, name: &str) -> Result<Self, String> {
        self.project_with_layout(|layout| {
            layout
                .record_field_index(name)
                .map(DynamicPathStep::Field)
                .ok_or_else(|| format!("{} has no field `{name}`", layout.rils_type()))
        })
    }

    /// Resolve against the parent so assigning a moved field does not read that field.
    pub fn project_with_layout(
        &self,
        resolve: impl FnOnce(&rils_value::DynamicLayout) -> Result<DynamicPathStep, String>,
    ) -> Result<Self, String> {
        let layout = self.with_view(|view| view.layout())??;
        let step = resolve(&layout)?;
        if let DynamicPathStep::Field(index) = step {
            if layout.field_count().is_none_or(|len| index >= len) {
                return Err(format!("field index {index} is out of bounds"));
            }
            let mut projected = self.clone();
            projected.path.push(step);
            return Ok(projected);
        }
        self.project(step)
    }

    /// Project an active sum or sequence without materializing its parents.
    pub fn project(&self, step: DynamicPathStep) -> Result<Self, String> {
        let mut projected = self.clone();
        projected.path.push(step);
        projected.with_view(|_| ())?;
        Ok(projected)
    }

    pub fn take(&self) -> Result<Value, String> {
        self.check_registered_children()?;
        let layout = self.with_view(|view| {
            if view.is_partially_moved()? {
                return Err("cannot move a partially moved native value".into());
            }
            view.layout()
        })??;
        let payload = if layout.is_copy()
            && !self.with_view(super::runtime_layouts::contains_noncopy_callable)??
        {
            self.with_view(|view| view.copy_owned())??
        } else {
            self.object
                .with_mut(|value| value.take_path_field(&self.path))??
        };
        expose(payload, self.codec.clone())
    }

    /// Inspect a stored lexical reference without moving it when continuing a place projection.
    /// This preserves its source lease and never reads the referenced payload.
    pub fn stored_reference(&self) -> Result<Option<Rc<ReferenceValue>>, String> {
        if !matches!(
            self.field_layout()?.rils_type(),
            crate::Type::Reference { .. }
        ) {
            return Ok(None);
        }
        self.check_registered_children()?;
        let reference = self.with_view(|view| {
            if view.layout()?.is_rust_type::<Rc<ReferenceValue>>() {
                view.with_rust::<Rc<ReferenceValue>, _>(Rc::clone)
            } else {
                Err("native reference field did not decode to a reference".into())
            }
        })??;
        Ok(Some(reference))
    }

    pub fn assign(&self, value: Value) -> Result<(), String> {
        // Replacing a parent cannot invalidate references inside a registered leaf.
        let live = if matches!(self.path.last(), Some(DynamicPathStep::Field(_))) {
            self.object
                .with(|payload| payload.path_field_is_live(&self.path))??
        } else {
            true
        };
        if live
            && self.with_view(|view| {
                self.codec.any_native_child(
                    view,
                    &mut Value::has_active_references,
                    super::record_codec::native::NativeChildState::References,
                )
            })??
        {
            return Err("cannot replace a referenced native child".into());
        }
        let layout = self.field_layout()?;
        let mut codec = self.codec.as_ref().clone().with_owned_conversion();
        let value = codec.into_native(value, layout.clone())?;
        let previous = self
            .object
            .with_mut(|payload| payload.replace_path_owned(&self.path, value))??;
        self.with_view(|view| self.codec.commit_view_declarations(&codec, view))??;
        drop(previous);
        Ok(())
    }

    pub fn field_layout(&self) -> Result<Rc<rils_value::DynamicLayout>, String> {
        if matches!(self.path.last(), Some(DynamicPathStep::Field(_))) {
            self.object
                .with(|value| value.path_field_layout(&self.path))?
        } else {
            self.with_view(|view| view.layout())?
        }
    }

    pub fn borrow(
        &self,
        mutable: bool,
        guard: Option<Rc<ReferenceValue>>,
    ) -> Result<ReferenceValue, String> {
        self.with_view(|view| check_borrowable(&view))??;
        ReferenceValue::new_native_path(
            self.object.clone(),
            self.path.clone(),
            mutable,
            guard,
            self.codec.clone(),
        )
    }

    fn check_registered_children(&self) -> Result<(), String> {
        use super::record_codec::native::NativeChildState;
        for (state, predicate) in [
            (
                NativeChildState::Partial,
                Value::is_partially_moved as fn(&Value) -> bool,
            ),
            (
                NativeChildState::References,
                Value::has_active_references as fn(&Value) -> bool,
            ),
        ] {
            if self.with_view(|view| {
                self.codec
                    .any_native_child(view, &mut |value| predicate(value), state)
            })?? {
                return Err("cannot move a referenced or partially moved native child".into());
            }
        }
        Ok(())
    }
}
