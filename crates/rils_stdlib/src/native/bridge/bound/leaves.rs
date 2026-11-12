//! Checked native leaves and dynamically typed payloads share the bound protocol.
use std::rc::Rc;

use rils_value::DynamicValueRef;

use super::{
    BoundBorrow, BoundContext, BoundNative, BoundPlan, BoundRoundTrip, DynamicLayout, DynamicValue,
};
use crate::{
    host_value::RilsHostType,
    native::bridge::{
        NativeGenerator, NativeInput, NativeOutput, OutputContext, OutputPlan, OutputRef,
    },
};

impl BoundNative for DynamicValue {
    fn bind(
        layout: Rc<DynamicLayout>,
        _context: &impl BoundContext,
    ) -> Result<BoundPlan<Self>, String> {
        let expected = layout.clone();
        Ok(
            BoundPlan::new_checked(layout, |_| Ok(()), |value| value, |value| value)
                .with_output_check(move |value| {
                    if !expected.compatible_with(value.descriptor()) {
                        return Err("dynamic bound output has a different layout".into());
                    }
                    if value.view().is_partially_moved()? || value.has_active_references()? {
                        return Err("cannot transfer a moved or referenced bound output".into());
                    }
                    Ok(())
                }),
        )
    }
}

impl BoundRoundTrip for DynamicValue {}

impl BoundBorrow for DynamicValue {
    type Borrowed<'a> = DynamicValueRef<'a>;

    fn borrow<'a>(
        plan: &BoundPlan<Self>,
        value: DynamicValueRef<'a>,
    ) -> Result<Self::Borrowed<'a>, String> {
        plan.validate(value.clone())?;
        Ok(value)
    }
}

macro_rules! native_leaf {
    ($($ty:ty),* $(,)?) => {$(
        impl BoundNative for $ty {
            fn bind(layout: Rc<DynamicLayout>, _context: &impl BoundContext) -> Result<BoundPlan<Self>, String> {
                bind_leaf::<Self>(layout)
            }
        }
        impl BoundRoundTrip for $ty {}
    )*};
}

native_leaf!(
    (),
    bool,
    char,
    i8,
    i16,
    i32,
    i64,
    i128,
    isize,
    u8,
    u16,
    u32,
    u64,
    u128,
    usize,
    f32,
    f64,
    crate::stdlib::string::String
);

impl BoundNative for String {
    fn bind(
        layout: Rc<DynamicLayout>,
        _context: &impl BoundContext,
    ) -> Result<BoundPlan<Self>, String> {
        if !layout.is_rust_type::<crate::stdlib::string::String>() {
            return Err("native string conversion requires its declared Rust wrapper".into());
        }
        bind_leaf::<Self>(layout)
    }
}

impl BoundRoundTrip for String {}

macro_rules! copy_borrow {
    ($($ty:ty),* $(,)?) => {$(
        impl BoundBorrow for $ty {
            type Borrowed<'a> = Self;
            fn borrow<'a>(plan: &BoundPlan<Self>, value: DynamicValueRef<'a>) -> Result<Self::Borrowed<'a>, String> {
                plan.validate(value.clone())?;
                <Self as RilsHostType>::with_composed_ref(value, |value| *value)
            }
        }
    )*};
}

copy_borrow!(
    (),
    bool,
    char,
    i8,
    i16,
    i32,
    i64,
    i128,
    isize,
    u8,
    u16,
    u32,
    u64,
    u128,
    usize,
    f32,
    f64
);

// Only the explicit leaf list above receives reversible conversion capability.
// Arbitrary user-defined fallible NativeInput/NativeOutput pairs do not.
fn bind_leaf<T: NativeInput + NativeOutput + RilsHostType>(
    layout: Rc<DynamicLayout>,
) -> Result<BoundPlan<T>, String> {
    if layout.rils_type() != &T::input_type()
        || (!layout.is_rust_type::<T>() && !layout.is_rust_type::<T::Native>())
    {
        return Err(format!(
            "native leaf {} has a different bound layout",
            std::any::type_name::<T>()
        ));
    }
    let output = T::prepare(&LeafContext(layout.clone()))?;
    Ok(BoundPlan::new_checked(
        layout,
        |_| Ok(()),
        |value| T::decode(value).unwrap_or_else(|message| panic!("checked native leaf: {message}")),
        move |value| output.encode(value).expect("checked native leaf layout"),
    ))
}

struct LeafContext(Rc<DynamicLayout>);

impl OutputContext for LeafContext {
    fn layout(&self, ty: &super::Type) -> Result<Rc<DynamicLayout>, String> {
        if self.0.rils_type() == ty {
            Ok(self.0.clone())
        } else {
            Err("native leaf output requested another language type".into())
        }
    }

    fn plan<T: NativeOutput>(&self) -> Result<OutputRef<T>, String> {
        // Standard Rust aliases (notably String) delegate to their declared
        // wrapper. Every requested layout must still match this exact leaf.
        Ok(T::prepare(self)?.into())
    }

    fn generator_plan(
        &self,
        _ty: super::Type,
        _item: super::Type,
    ) -> Result<OutputPlan<NativeGenerator>, String> {
        Err("native leaf output cannot create a generator".into())
    }
}
