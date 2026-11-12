//! Declaration-owned conversions bound to a concrete language layout.
use std::{any::Any, collections::HashMap, rc::Rc};

use rils_value::DynamicValueRef;

use super::{DynamicLayout, DynamicValue, Type};

mod cache;
mod enumeration;
mod leaves;
pub use cache::BoundPlans;
pub use enumeration::EnumShape;

/// A Rust representation whose language type is supplied by its call site.
pub trait BoundNative: Sized + 'static {
    fn bind(
        layout: Rc<DynamicLayout>,
        context: &impl BoundContext,
    ) -> Result<BoundPlan<Self>, String>;
}

/// The context owns both plan caches and any execution-specific leaf conversion.
/// It must not reuse a cache across conflicting declaration environments.
pub trait BoundContext {
    fn plan<T: BoundNative>(&self, layout: Rc<DynamicLayout>) -> Result<Rc<BoundPlan<T>>, String>;

    fn carrier<T: 'static>(&self, _layout: Rc<DynamicLayout>) -> Result<BoundPlan<T>, String> {
        Err(format!(
            "no bound carrier conversion for {}",
            std::any::type_name::<T>()
        ))
    }
}

/// An actual borrowed representation, independent of the owned Rust layout.
pub trait BoundBorrow: BoundNative {
    type Borrowed<'a>;

    fn borrow<'a>(
        plan: &BoundPlan<Self>,
        value: DynamicValueRef<'a>,
    ) -> Result<Self::Borrowed<'a>, String>;
}

/// A checked, reversible mapping suitable for a temporary mutable receiver.
///
/// Implementations must ensure that, after successful validation, checked
/// decoding cannot fail or panic and encoding any valid value of this bound
/// representation restores a complete value with the same layout. This is a
/// stronger contract than the ordinary, fallible NativeInput/NativeOutput pair.
/// Violations are programming errors; this is not an unsafe memory contract.
pub trait BoundRoundTrip: BoundNative {}

type Validator = dyn for<'a> Fn(DynamicValueRef<'a>) -> Result<(), String>;
type OutputValidator<T> = dyn Fn(&T) -> Result<(), String>;

pub struct BoundPlan<T> {
    layout: Rc<DynamicLayout>,
    operations: Operations<T>,
    validate_output: Option<Box<OutputValidator<T>>>,
    state: Option<Box<dyn Any>>,
}

enum Operations<T> {
    Closures {
        validate: Box<Validator>,
        decode: Box<dyn Fn(DynamicValue) -> T>,
        encode: Box<dyn Fn(T) -> DynamicValue>,
    },
    Shared(Box<dyn SharedOperations<T>>),
}

trait SharedOperations<T> {
    fn state(&self) -> &dyn Any;
    fn validate(&self, value: DynamicValueRef<'_>) -> Result<(), String>;
    fn decode(&self, value: DynamicValue) -> T;
    fn encode(&self, value: T) -> DynamicValue;
    fn validate_output(&self, value: &T) -> Result<(), String>;
}

type StateValidator<S> = for<'a> fn(&S, DynamicValueRef<'a>) -> Result<(), String>;

struct SharedState<S, T> {
    state: S,
    validate: StateValidator<S>,
    decode: fn(&S, DynamicValue) -> T,
    encode: fn(&S, T) -> DynamicValue,
    validate_output: fn(&S, &T) -> Result<(), String>,
}

impl<S: 'static, T> SharedOperations<T> for SharedState<S, T> {
    fn state(&self) -> &dyn Any {
        &self.state
    }
    fn validate(&self, value: DynamicValueRef<'_>) -> Result<(), String> {
        (self.validate)(&self.state, value)
    }
    fn decode(&self, value: DynamicValue) -> T {
        (self.decode)(&self.state, value)
    }
    fn encode(&self, value: T) -> DynamicValue {
        (self.encode)(&self.state, value)
    }
    fn validate_output(&self, value: &T) -> Result<(), String> {
        (self.validate_output)(&self.state, value)
    }
}

impl<T: 'static> BoundPlan<T> {
    /// Build a plan from preflight validation and checked structural moves.
    /// Checked closures may assume their inputs satisfy this plan's contract.
    pub fn new_checked(
        layout: Rc<DynamicLayout>,
        validate: impl for<'a> Fn(DynamicValueRef<'a>) -> Result<(), String> + 'static,
        decode: impl Fn(DynamicValue) -> T + 'static,
        encode: impl Fn(T) -> DynamicValue + 'static,
    ) -> Self {
        Self {
            layout,
            operations: Operations::Closures {
                validate: Box::new(validate),
                decode: Box::new(decode),
                encode: Box::new(encode),
            },
            validate_output: None,
            state: None,
        }
    }

    /// Store a declaration's field plans once and use noncapturing conversion
    /// functions. This avoids a separate state allocation for each call phase.
    pub fn from_state<S: 'static>(
        layout: Rc<DynamicLayout>,
        state: S,
        validate: StateValidator<S>,
        decode: fn(&S, DynamicValue) -> T,
        encode: fn(&S, T) -> DynamicValue,
        validate_output: fn(&S, &T) -> Result<(), String>,
    ) -> Self {
        Self {
            layout,
            operations: Operations::Shared(Box::new(SharedState {
                state,
                validate,
                decode,
                encode,
                validate_output,
            })),
            validate_output: None,
            state: None,
        }
    }

    pub fn with_state<S: 'static>(mut self, state: S) -> Self {
        self.state = Some(Box::new(state));
        self
    }

    pub fn state<S: 'static>(&self) -> Result<&S, String> {
        let state = self.state.as_deref().or_else(|| match &self.operations {
            Operations::Shared(operations) => Some(operations.state()),
            Operations::Closures { .. } => None,
        });
        state
            .and_then(|state| state.downcast_ref())
            .ok_or_else(|| "bound conversion plan has conflicting declaration state".into())
    }

    pub fn with_output_check(
        mut self,
        validate: impl Fn(&T) -> Result<(), String> + 'static,
    ) -> Self {
        self.validate_output = Some(Box::new(validate));
        self
    }

    pub fn layout(&self) -> &Rc<DynamicLayout> {
        &self.layout
    }

    pub fn validate(&self, value: DynamicValueRef<'_>) -> Result<(), String> {
        let actual = value.layout()?;
        if !self.layout.compatible_with(&actual) {
            return Err(format!(
                "bound input expects {}, found {}",
                self.layout.rils_type(),
                actual.rils_type()
            ));
        }
        if value.is_partially_moved()? {
            return Err("cannot convert a partially moved bound input".into());
        }
        match &self.operations {
            Operations::Closures { validate, .. } => validate(value),
            Operations::Shared(operations) => operations.validate(value),
        }
    }

    pub fn validate_output(&self, value: &T) -> Result<(), String> {
        if let Some(validate) = &self.validate_output {
            validate(value)
        } else {
            match &self.operations {
                Operations::Shared(operations) => operations.validate_output(value),
                Operations::Closures { .. } => Ok(()),
            }
        }
    }

    pub fn decode(&self, value: DynamicValue) -> Result<T, String> {
        self.validate(value.view())?;
        if value.has_active_references()? {
            return Err("cannot consume a referenced bound input".into());
        }
        Ok(self.decode_checked(value))
    }

    /// Used only after the complete input has passed preflight checks.
    pub fn decode_checked(&self, value: DynamicValue) -> T {
        match &self.operations {
            Operations::Closures { decode, .. } => decode(value),
            Operations::Shared(operations) => operations.decode(value),
        }
    }

    pub fn encode(&self, value: T) -> Result<DynamicValue, String> {
        self.validate_output(&value)?;
        let value = self.encode_checked(value);
        self.validate(value.view())?;
        Ok(value)
    }

    /// Used to compose validated mappings and restore a mutable receiver.
    pub fn encode_checked(&self, value: T) -> DynamicValue {
        match &self.operations {
            Operations::Closures { encode, .. } => encode(value),
            Operations::Shared(operations) => operations.encode(value),
        }
    }
}

impl<T: BoundRoundTrip> BoundPlan<T> {
    /// Preserve the current Rust receiver after success, an error returned by
    /// the method, or unwinding. This does not undo method side effects.
    pub fn edit<R>(
        &self,
        value: &mut DynamicValue,
        call: impl FnOnce(&mut T) -> R,
    ) -> Result<R, String> {
        self.validate(value.view())?;
        let native = self.decode_checked(value.take_owned()?);
        let mut restore = Restore {
            plan: self,
            target: value,
            value: Some(native),
        };
        let result = call(restore.value.as_mut().expect("active native edit"));
        drop(restore);
        Ok(result)
    }
}

struct Restore<'a, T: 'static> {
    plan: &'a BoundPlan<T>,
    target: &'a mut DynamicValue,
    value: Option<T>,
}

impl<T: 'static> Drop for Restore<'_, T> {
    fn drop(&mut self) {
        let value = self
            .plan
            .encode_checked(self.value.take().expect("active native edit"));
        assert!(
            self.plan.layout.compatible_with(value.descriptor()),
            "reversible native conversion changed its receiver layout"
        );
        *self.target = value;
    }
}

/// Bind generic names against the canonical declaration type before decoding.
pub fn bind_parameters(
    actual: &Type,
    declaration_name: &str,
    parameters: &[&str],
) -> Result<HashMap<String, Type>, String> {
    if !actual.is_concrete_type() {
        return Err(format!(
            "bound native conversion requires a concrete type: {actual}"
        ));
    }
    let arguments = parameters
        .iter()
        .map(|name| Type::Variable((*name).into()))
        .collect::<Vec<_>>();
    let pattern =
        Type::from_builtin_name(declaration_name, &arguments).unwrap_or_else(|| Type::Named {
            name: declaration_name.into(),
            arguments,
        });
    let mut bindings = HashMap::new();
    rils_syntax::types::infer_generic_arguments(&pattern, actual, &mut bindings)?;
    Ok(bindings)
}
