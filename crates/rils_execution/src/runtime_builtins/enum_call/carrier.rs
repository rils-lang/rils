//! The execution carrier retains native owners at a generic Rust call boundary.
use std::{cell::RefCell, rc::Rc};

use rils_stdlib::native::bridge::{
    BoundBorrow, BoundContext, BoundNative, BoundPlan, BoundRoundTrip,
};
use rils_value::{DynamicLayout, DynamicValueRef};

use crate::{Value, value::record_codec::NativeRecordCodec};

impl BoundNative for Value {
    fn bind(
        layout: Rc<DynamicLayout>,
        context: &impl BoundContext,
    ) -> Result<BoundPlan<Self>, String> {
        context.carrier(layout)
    }
}

// Generated generic methods can move and borrow this carrier, but cannot forge
// its concrete payload. Every argument and callback return is normalized through
// the bound plan before it reaches such a method.
impl BoundRoundTrip for Value {}

impl BoundBorrow for Value {
    type Borrowed<'a> = DynamicValueRef<'a>;

    fn borrow<'a>(
        plan: &BoundPlan<Self>,
        view: DynamicValueRef<'a>,
    ) -> Result<Self::Borrowed<'a>, String> {
        plan.validate(view.clone())?;
        Ok(view)
    }
}

pub(super) fn plan(
    layout: Rc<DynamicLayout>,
    codec: Rc<RefCell<NativeRecordCodec>>,
) -> Result<BoundPlan<Value>, String> {
    if !layout.rils_type().is_concrete_type() {
        return Err("native carrier requires a concrete language type".into());
    }
    let expected = layout.clone();
    let output = layout.clone();
    let decode = codec.clone();
    let encode = codec;
    Ok(BoundPlan::new_checked(
        layout.clone(),
        move |view| {
            if !expected.compatible_with(view.layout()?.as_ref()) {
                return Err("native carrier has a different layout".into());
            }
            if view.is_partially_moved()? {
                return Err("native carrier is partially moved".into());
            }
            Ok(())
        },
        move |value| {
            crate::value::native_instance::from_native(value, Rc::new(decode.borrow().clone()))
                .expect("checked native carrier retains its original payload layout")
        },
        move |value| {
            encode
                .borrow_mut()
                .into_native(value, layout.clone())
                .expect("checked native carrier preserves its bound layout and ownership")
        },
    )
    .with_output_check(move |value| {
        if crate::Type::of_value(value).as_ref() != Some(output.rils_type()) {
            return Err("native carrier output has a different language type".into());
        }
        if value.is_partially_moved() || value.has_active_references() {
            return Err("cannot transfer a moved or referenced native carrier".into());
        }
        let (layout, unique) = match value {
            Value::Native(value) => (
                value.descriptor().layout_handle(),
                value.is_uniquely_owned(),
            ),
            Value::Dynamic(value) => (
                value.descriptor().layout_handle(),
                value.is_uniquely_owned(),
            ),
            Value::HostObject(_) => return Ok(()),
        };
        if !output.compatible_with(&layout) {
            return Err("native carrier output has a different layout".into());
        }
        if !unique && !value.is_copy() {
            return Err("native carrier output is shared and cannot be moved".into());
        }
        Ok(())
    }))
}
