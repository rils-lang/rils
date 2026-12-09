//! Declaration-bound conversion services, independent of concrete enum names.
use std::{any::Any, cell::RefCell, rc::Rc};

use rils_stdlib::native::bridge::{
    BoundContext, BoundNative, BoundPlan, BoundPlans, BoundRoundTrip,
};
use rils_value::{DynamicLayout, DynamicValueRef};

use super::NativeOwnedContext;
use crate::{
    Type, Value,
    value::{borrowed, native_receiver::NativeReceiver, record_codec::NativeRecordCodec},
};

mod carrier;
mod layouts;
mod signature;

#[cfg(test)]
#[path = "../../tests/unit/native_enum_call.rs"]
mod tests;

pub(crate) struct Call {
    signature: signature::Signature,
    codec: Rc<RefCell<NativeRecordCodec>>,
    hosts: Vec<Rc<crate::value::HostType>>,
    plans: BoundPlans,
    layouts: layouts::Layouts,
}

impl Call {
    pub(crate) fn prepare(
        site: &super::MemberSite,
        arguments: &[Value],
        context: &NativeOwnedContext,
        expected: Option<&Type>,
    ) -> Result<Self, String> {
        let (owner, member) = site.get()?;
        if member.receiver == Some(rils_builtins::ReceiverMode::Mutable)
            && !arguments.first().is_some_and(|value| {
                value
                    .as_reference()
                    .is_some_and(|reference| reference.mutable)
            })
        {
            return Err("native method requires a mutable binding (`&mut self`)".into());
        }
        let types = arguments
            .iter()
            .map(|value| Type::of_value(value).ok_or("native argument has no concrete type"))
            .collect::<Result<Vec<_>, _>>()?;
        let signature = signature::Signature::resolve(owner, member, &types, expected)?;
        let call = Self {
            signature,
            codec: Rc::new(RefCell::new(
                NativeRecordCodec::with_definitions(&context.structs, &context.enums)
                    .with_owned_conversion(),
            )),
            hosts: context.hosts.clone(),
            plans: BoundPlans::default(),
            layouts: layouts::Layouts::default(),
        };
        // Existing aggregate storage is authoritative for its concrete layout.
        // Retain it before scalar arguments can introduce boundary wrappers.
        for argument in arguments {
            if matches!(argument, Value::Dynamic(_)) || argument.as_reference().is_some() {
                borrowed::with_referent(argument, |read| match read {
                    borrowed::Read::View(view) => call.layouts.retain(view.layout()?),
                    _ => Ok(()),
                })??;
            }
        }
        for argument in arguments {
            call.retain(argument)?;
        }
        // Resolve every stored input and output before an owned frame is consumed.
        // Callable signatures describe callbacks and `&str` borrows a text view,
        // neither of which materializes an owned aggregate output slot.
        call.layout(call.receiver_type())?;
        for ty in call
            .signature
            .parameters
            .iter()
            .chain(std::iter::once(call.result_type()))
        {
            if !matches!(ty, Type::Function { .. }) && !is_str_ref(ty) {
                call.layout(ty)?;
            }
        }
        Ok(call)
    }

    fn retain(&self, value: &Value) -> Result<(), String> {
        if let Value::Native(value) = value {
            let descriptor = value.descriptor_handle();
            // A scalar argument may use a different Rust wrapper from its
            // aggregate layout. Retain custom operations only for the actual
            // registered representation; conversion handles the other boundary.
            if self.layout(descriptor.rils_type()).map_or(true, |layout| {
                layout.compatible_with(&descriptor.layout_handle())
            }) {
                self.codec.borrow_mut().register_native_type(descriptor)?;
            }
        }
        let mut codec = self.codec.borrow_mut();
        if let Some(source) = borrowed::native_codec(value)? {
            borrowed::with_referent(value, |read| match read {
                borrowed::Read::View(view) => codec.retain_view_declarations(&source, view),
                _ => Ok(()),
            })??;
        }
        Ok(())
    }

    pub(crate) fn receiver_type(&self) -> &Type {
        &self.signature.owner
    }

    pub(crate) fn argument_type(&self, index: usize) -> &Type {
        &self.signature.parameters[index]
    }

    pub(crate) fn result_type(&self) -> &Type {
        &self.signature.result
    }

    pub(crate) fn layout(&self, ty: &Type) -> Result<Rc<DynamicLayout>, String> {
        if let Some(layout) = self.layouts.get(ty) {
            return Ok(layout);
        }
        let layout = self.codec.borrow().resolve_bound_layout(
            ty,
            &self.hosts,
            self.layouts.inline_snapshot(),
        )?;
        self.layouts.retain(layout.clone())?;
        Ok(layout)
    }

    pub(crate) fn plan<T: BoundNative>(&self, ty: &Type) -> Result<Rc<BoundPlan<T>>, String> {
        BoundContext::plan(self, self.layout(ty)?)
    }

    pub(crate) fn decode_with<T: BoundNative>(
        &self,
        value: Value,
        plan: &BoundPlan<T>,
    ) -> Result<T, String> {
        self.retain(&value)?;
        let native = self
            .codec
            .borrow_mut()
            .into_native(value, plan.layout().clone())?;
        plan.decode(native)
    }

    pub(crate) fn decode_str(&self, value: Value) -> Result<String, String> {
        let reference = value.as_reference().ok_or("native method expects `&str`")?;
        reference.with_str(str::to_owned)
    }

    pub(crate) fn encode_with<T: BoundNative>(
        &self,
        value: T,
        plan: &BoundPlan<T>,
    ) -> Result<Value, String> {
        let native = plan.encode(value)?;
        self.codec.borrow().from_native(native)
    }

    pub(crate) fn with_shared<R>(
        &self,
        value: &Value,
        call: impl FnOnce(DynamicValueRef<'_>) -> Result<R, String>,
    ) -> Result<R, String> {
        let receiver = NativeReceiver::from_value(value)?
            .ok_or("native receiver requires declared storage")?;
        receiver.with(call)?
    }

    pub(crate) fn with_mut<T: BoundRoundTrip, R>(
        &self,
        value: &Value,
        plan: &BoundPlan<T>,
        call: impl FnOnce(&mut T) -> R,
    ) -> Result<R, String> {
        if !value
            .as_reference()
            .is_some_and(|reference| reference.mutable)
        {
            return Err("native mutation requires `&mut self`".into());
        }
        let receiver = NativeReceiver::from_value(value)?
            .ok_or("native receiver requires declared storage")?;
        let mut commit = CommitReceiver {
            receiver: &receiver,
            codec: &self.codec,
            completed: false,
        };
        let result = receiver.with_mut(|mut view| {
            plan.validate(view.view())?;
            view.with_edit(|value| plan.edit(value, call))?
        })??;
        // Publish declarations even when the method's own Result is Err. Its
        // effective receiver mutations have already been restored at this point.
        receiver.commit_codec(&self.codec.borrow())?;
        commit.completed = true;
        Ok(result)
    }
}

// Bytes are restored by the inner edit guard before the owner's Rust borrow
// ends. During unwind publish their declaration context only after that borrow
// has been released, so future reads retain the newly installed child types.
struct CommitReceiver<'a> {
    receiver: &'a NativeReceiver,
    codec: &'a RefCell<NativeRecordCodec>,
    completed: bool,
}

impl Drop for CommitReceiver<'_> {
    fn drop(&mut self) {
        if !self.completed
            && let Ok(codec) = self.codec.try_borrow()
        {
            let _ = self.receiver.commit_codec(&codec);
        }
    }
}

fn is_str_ref(ty: &Type) -> bool {
    matches!(ty, Type::Reference { mutable: false, inner } if **inner == Type::Str)
}

impl BoundContext for Call {
    fn plan<T: BoundNative>(&self, layout: Rc<DynamicLayout>) -> Result<Rc<BoundPlan<T>>, String> {
        self.plans.plan(layout, self)
    }

    fn carrier<T: 'static>(&self, layout: Rc<DynamicLayout>) -> Result<BoundPlan<T>, String> {
        let plan: Box<dyn Any> = Box::new(carrier::plan(layout, self.codec.clone())?);
        plan.downcast::<BoundPlan<T>>()
            .map(|plan| *plan)
            .map_err(|_| "unsupported native call carrier".into())
    }
}
