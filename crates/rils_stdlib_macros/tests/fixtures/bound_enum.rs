pub struct OwnedLeaf(pub i32);

impl rils_stdlib::native::bridge::NativeOutput for OwnedLeaf {
    fn output_type() -> rils_stdlib::Type {
        rils_stdlib::Type::I32
    }
    fn prepare(
        context: &impl rils_stdlib::native::bridge::OutputContext,
    ) -> Result<rils_stdlib::native::bridge::OutputPlan<Self>, String> {
        let layout = context.layout(&Self::output_type())?;
        Ok(rils_stdlib::native::bridge::OutputPlan::new(
            layout,
            |value: Self, layout| rils_value::DynamicValue::from_rust(layout, value.0),
        ))
    }
}

impl rils_stdlib::native::bridge::BoundNative for OwnedLeaf {
    fn bind(
        layout: std::rc::Rc<rils_value::DynamicLayout>,
        context: &impl rils_stdlib::native::bridge::BoundContext,
    ) -> Result<rils_stdlib::native::bridge::BoundPlan<Self>, String> {
        let leaf = context.plan::<i32>(layout.clone())?;
        let validate = leaf.clone();
        let decode = leaf.clone();
        Ok(rils_stdlib::native::bridge::BoundPlan::new_checked(
            layout,
            move |view| validate.validate(view),
            move |value| Self(decode.decode_checked(value)),
            move |value: Self| leaf.encode_checked(value.0),
        ))
    }
}

#[rils_stdlib_macros::decl_rils(core::enum_fixture)]
mod native {
    use super::OwnedLeaf;

    #[rils_enum]
    #[rils_bound]
    pub enum OwnedOnly {
        Value(OwnedLeaf),
    }

    impl OwnedOnly {
        #[export_rils]
        pub fn into_number(self) -> i32 {
            let Self::Value(value) = self;
            value.0
        }
    }

    #[rils_enum]
    pub enum Envelope<T, E> {
        Empty,
        Pair(T, E),
        Label { error: E, code: i32 },
    }

    impl<T, E> Envelope<T, E> {
        #[export_rils]
        pub fn is_empty(&self) -> bool {
            matches!(self, Self::Empty)
        }

        #[export_rils]
        pub fn code(&self) -> i32 {
            match self {
                Self::Label { code, .. } => *code,
                _ => 0,
            }
        }

        #[export_rils]
        pub fn replace(&mut self, next: Self) -> Self {
            std::mem::replace(self, next)
        }

        #[export_rils]
        pub fn clear_then_fail(&mut self) -> i32 {
            *self = Self::Empty;
            panic!("cleared");
        }

        #[export_rils]
        pub fn map<U, F>(self, transform: F) -> Envelope<U, E>
        where
            F: FnOnce(T) -> U,
        {
            match self {
                Self::Empty => Envelope::Empty,
                Self::Pair(value, error) => Envelope::Pair(transform(value), error),
                Self::Label { error, code } => Envelope::Label { error, code },
            }
        }
    }
}

pub use native::{Envelope, OwnedOnly};
