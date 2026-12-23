//! Construct typed sums and propagate errors directly into native storage.

use std::{cell::OnceCell, rc::Rc};

use rils_value::DynamicValue;

use super::{NativeRecordCodec, Type, TypedStorageContext, Value};

impl TypedStorageContext<'_> {
    pub fn construct_option(&self, ty: &Type, item: Option<Value>) -> Result<Value, String> {
        let ty = super::declarations::storage_type(ty);
        let Type::Option(_) = &ty else {
            return Err("Option construction requires an Option type".into());
        };
        if !ty.is_concrete_type() {
            return Err(format!(
                "cannot infer the complete native Option type: {ty}"
            ));
        }
        PreparedOption::new(self, &ty, item.as_ref())?.construct(item)
    }

    pub fn construct_result(
        &self,
        ty: &Type,
        branch: Result<Value, Value>,
    ) -> Result<Value, String> {
        let ty = super::declarations::storage_type(ty);
        let Type::Result(_, _) = &ty else {
            return Err("Result construction requires a Result type".into());
        };
        if !ty.is_concrete_type() {
            return Err(format!(
                "cannot infer the complete native Result type: {ty}"
            ));
        }
        let layout = self.layout(&ty)?;
        let (index, item) = match branch {
            Ok(item) => (0, item),
            Err(item) => (1, item),
        };
        let child = layout
            .variant_alternatives()
            .and_then(|alternatives| alternatives.get(index).cloned())
            .ok_or("Result has no branch layout")?
            .clone();
        let mut codec =
            NativeRecordCodec::with_definitions(self.structs, self.enums).with_owned_conversion();
        let item = codec.into_native(item, child)?;
        let payload = DynamicValue::variant(layout, index, item)?;
        super::super::native_instance::from_native(payload, Rc::new(codec))
    }

    /// Only `?` may replace the inactive Ok witness. Ordinary assignments must
    /// still match both generic arguments, including the inactive branch.
    pub fn propagate_result_error(&self, value: Value, expected: &Type) -> Result<Value, String> {
        match self.propagate_result_error_with(value, expected, |error, err_ty| {
            Err(format!(
                "type mismatch: expected {err_ty}, found {}",
                error.type_name()
            ))
        }) {
            Ok(result) => result,
            Err(message) => Err(message),
        }
    }

    /// Propagates a `Result::Err` value into `expected`, converting its error payload via
    /// `convert` when the payload does not already match `expected`'s error type.
    pub fn propagate_result_error_with<E>(
        &self,
        value: Value,
        expected: &Type,
        convert: impl FnOnce(Value, &Type) -> Result<Value, E>,
    ) -> Result<Result<Value, String>, E> {
        let expected = super::declarations::storage_type(expected);
        let Type::Result(_, error_type) = &expected else {
            return Ok(Err("the `?` operator requires a Result return type".into()));
        };
        let branch = match super::super::dynamic_result::take_owned_with_definitions(
            value,
            self.structs,
            self.enums,
        ) {
            Ok(branch) => branch,
            Err(error) => return Ok(Err(error)),
        };
        let Err(error) = branch else {
            return Ok(Err("error propagation requires Err".into()));
        };
        let error = if error_type.accepts(&error) {
            error
        } else {
            let converted = convert(error, error_type)?;
            if !error_type.accepts(&converted) {
                return Ok(Err(format!(
                    "type mismatch: expected {error_type}, found {}",
                    converted.type_name()
                )));
            }
            converted
        };
        Ok(self.construct_result(&expected, Err(error)))
    }

    /// Propagates an `Option::None` value into `expected`, rejecting mismatched carriers.
    pub fn propagate_option_none(&self, value: Value, expected: &Type) -> Result<Value, String> {
        let expected = super::declarations::storage_type(expected);
        let Type::Option(_) = &expected else {
            return Err("the `?` operator on `Option` requires an `Option` return type".into());
        };
        if super::super::sum::branch(&value)? != Some(super::super::borrowed_sum::Branch::None) {
            return Err(format!(
                "the `?` operator can only be used on `Result` in a function that returns `Result`, found return type `{expected}`"
            ));
        }
        self.construct_option(&expected, None)
    }
}

/// A complete Option layout and its declarations, prepared before moving a source.
pub(crate) struct PreparedOption {
    layout: Rc<rils_value::DynamicLayout>,
    codec: Rc<NativeRecordCodec>,
    descriptor: OnceCell<Rc<rils_value::DynamicType<Value>>>,
}

impl PreparedOption {
    /// Keep the resolved layout across generator calls. Each cursor owns its
    /// descriptor and declaration snapshot, including any subsequent writes.
    pub(crate) fn for_new_owner(&self) -> Self {
        Self {
            layout: self.layout.clone(),
            codec: Rc::new((*self.codec).clone()),
            descriptor: OnceCell::new(),
        }
    }

    pub(crate) fn item_type(&self) -> &Type {
        let Type::Option(item) = self.layout.rils_type() else {
            unreachable!("prepared Option layout")
        };
        item
    }

    pub(crate) fn codec(&self) -> &NativeRecordCodec {
        &self.codec
    }

    pub(crate) fn from_layout(
        item: Rc<rils_value::DynamicLayout>,
        codec: NativeRecordCodec,
    ) -> Result<Self, String> {
        Self::from_shared_layout(item, Rc::new(codec))
    }

    pub(crate) fn from_shared_layout(
        item: Rc<rils_value::DynamicLayout>,
        codec: Rc<NativeRecordCodec>,
    ) -> Result<Self, String> {
        Ok(Self {
            layout: rils_value::DynamicLayout::option(item)?,
            codec,
            descriptor: OnceCell::new(),
        })
    }

    pub(crate) fn construct_native(&self, item: Option<DynamicValue>) -> Result<Value, String> {
        let payload = match item {
            Some(item) => DynamicValue::some(self.layout.clone(), item)?,
            None => DynamicValue::none(self.layout.clone())?,
        };
        let descriptor = self.descriptor.get_or_init(|| {
            Rc::new(
                rils_value::DynamicType::new(self.layout.clone())
                    .register_metadata(self.codec.clone()),
            )
        });
        super::super::native_instance::with_descriptor(descriptor.clone(), payload)
            .map(Value::Dynamic)
    }

    pub(crate) fn new(
        context: &TypedStorageContext<'_>,
        ty: &Type,
        sample: Option<&Value>,
    ) -> Result<Self, String> {
        let Type::Option(item) = ty else {
            return Err("expected Option type".into());
        };
        if !ty.is_concrete_type() {
            return Err(format!(
                "cannot infer the complete native Option type: {ty}"
            ));
        }
        let mut codec = NativeRecordCodec::with_definitions(context.structs, context.enums)
            .with_owned_conversion();
        let child = match sample {
            Some(value) => codec.layout_for_value(value, item, context.hosts)?,
            None => codec.resolve_layout(item, context.hosts)?,
        };
        Ok(Self {
            layout: rils_value::DynamicLayout::option(child)?,
            codec: Rc::new(codec),
            descriptor: OnceCell::new(),
        })
    }

    pub(crate) fn construct(mut self, item: Option<Value>) -> Result<Value, String> {
        let payload = match item {
            Some(item) => {
                let child = self
                    .layout
                    .option_item()
                    .ok_or("Option has no item layout")?
                    .clone();
                DynamicValue::some(
                    self.layout,
                    Rc::make_mut(&mut self.codec).into_native(item, child)?,
                )?
            }
            None => DynamicValue::none(self.layout)?,
        };
        super::super::native_instance::from_native(payload, self.codec)
    }
}
