//! Signatures and captured values belong to the concrete call targets.
use super::*;
use crate::value::*;
use crate::{ast::EnumVariant, types::FunctionSignature};
impl CallTarget for UserFunction {
    fn capability(&self) -> CallableKind {
        self.typeck_results
            .as_ref()
            .and_then(|types| types.callable_capabilities.body(self.body.span))
            .unwrap_or(CallableKind::Once)
    }
    fn signature(&self) -> Option<Type> {
        let function = self;
        Some(function_type(function))
    }
    fn description(&self) -> String {
        format!("<fn {}>", self.name)
    }
}
impl CallTarget for BytecodeFunctionValue {
    fn capability(&self) -> CallableKind {
        if self.bound_arguments.iter().all(Value::is_copy) {
            self.capability
        } else {
            CallableKind::Once
        }
    }
    fn is_copy(&self) -> bool {
        self.bound_arguments.iter().all(Value::is_copy)
    }
    fn signature(&self) -> Option<Type> {
        Some(self.signature.substitute(&self.type_bindings))
    }
    fn description(&self) -> String {
        format!("<fn {}>", self.name)
    }
    fn visit_values(&self, visit: &mut dyn FnMut(&Value)) {
        for slot in &self.captures {
            if let Ok(value) = slot.borrow().read() {
                visit(&value);
            }
        }
        for value in &self.bound_arguments {
            visit(value);
        }
    }
}
/// Untyped host registrations still declare their calling convention and arity.
fn registered_signature(
    signature: &Option<FunctionSignature>,
    min: usize,
    max: usize,
) -> FunctionSignature {
    signature.clone().unwrap_or_else(|| FunctionSignature {
        parameters: (min == max).then(|| vec![Type::Unknown; min]),
        return_type: Type::Unknown,
    })
}

impl NativeFunction {
    pub(crate) fn declared_signature(&self) -> FunctionSignature {
        registered_signature(&self.signature, self.min_arity, self.max_arity)
    }
}
impl HostFunction {
    pub(crate) fn declared_signature(&self) -> FunctionSignature {
        registered_signature(&self.signature, self.min_arity, self.max_arity)
    }
}
impl CallTarget for NativeFunction {
    fn capability(&self) -> CallableKind {
        CallableKind::Shared
    }
    fn signature(&self) -> Option<Type> {
        Some(self.declared_signature().as_type())
    }
    fn description(&self) -> String {
        format!("<native fn {}>", self.name)
    }
}
impl CallTarget for HostFunction {
    fn capability(&self) -> CallableKind {
        CallableKind::Shared
    }
    fn signature(&self) -> Option<Type> {
        Some(self.declared_signature().as_type())
    }
    fn description(&self) -> String {
        format!("<host fn {}>", self.name)
    }
}
impl CallTarget for HostBoundMethod {
    fn capability(&self) -> CallableKind {
        if self.receiver.is_copy() {
            CallableKind::Shared
        } else {
            CallableKind::Once
        }
    }
    fn is_copy(&self) -> bool {
        self.receiver.is_copy()
    }
    fn signature(&self) -> Option<Type> {
        Some(self.function.declared_signature().as_type())
    }
    fn description(&self) -> String {
        format!("<bound host fn {}>", self.function.name)
    }
    fn visit_values(&self, visit: &mut dyn FnMut(&Value)) {
        visit(&self.receiver);
    }
}
impl CallTarget for VariantConstructor {
    fn capability(&self) -> CallableKind {
        CallableKind::Shared
    }
    fn signature(&self) -> Option<Type> {
        let constructor = self;
        {
            let variant = constructor
                .type_definition
                .variants
                .iter()
                .find(|variant| enum_variant_name(variant) == constructor.variant)?;
            let EnumVariant::Tuple { fields, .. } = variant else {
                return None;
            };
            Some(Type::function(
                fields.clone(),
                Type::Named {
                    name: constructor.type_definition.name.clone(),
                    arguments: constructor
                        .type_definition
                        .generic_parameters
                        .iter()
                        .map(|parameter| Type::Variable(parameter.name.clone()))
                        .collect(),
                },
            ))
        }
    }
    fn description(&self) -> String {
        format!(
            "<constructor {}::{}>",
            self.type_definition.name, self.variant
        )
    }
}
impl CallTarget for BoundMethod {
    fn capability(&self) -> CallableKind {
        if self.receiver.is_copy() {
            self.function.capability()
        } else {
            CallableKind::Once
        }
    }
    fn is_copy(&self) -> bool {
        self.receiver.is_copy()
    }
    fn signature(&self) -> Option<Type> {
        let method = self;
        {
            let mut signature = function_type(&method.function);
            if let Type::Function {
                parameters: Some(parameters),
                ..
            } = &mut signature
                && !parameters.is_empty()
            {
                parameters.remove(0);
            }
            Some(signature)
        }
    }
    fn description(&self) -> String {
        format!("<bound fn {}>", self.function.name)
    }
    fn visit_values(&self, visit: &mut dyn FnMut(&Value)) {
        visit(&self.receiver);
    }
}
impl CallTarget for BuiltinBoundMethod {
    fn capability(&self) -> CallableKind {
        if self.receiver.is_copy() {
            CallableKind::Shared
        } else {
            CallableKind::Once
        }
    }
    fn is_copy(&self) -> bool {
        self.receiver.is_copy()
    }
    fn signature(&self) -> Option<Type> {
        let method = self;
        {
            let receiver = Type::of_value(method.receiver.as_ref())?;
            let receiver = match receiver {
                Type::Reference { inner, .. } => *inner,
                receiver => receiver,
            };
            let signature = match method.method {
                crate::value::BuiltinMethod::Native(symbol) => {
                    if let Some((intrinsic, _)) = rils_builtins::intrinsic_by_symbol(symbol) {
                        match receiver {
                            Type::Integer(integer) => {
                                rils_frontend::standard_library::integer_intrinsic_type(
                                    intrinsic, integer,
                                )
                            }
                            Type::Float(float) => {
                                rils_frontend::standard_library::float_intrinsic_type(
                                    intrinsic, float,
                                )
                            }
                            _ => return None,
                        }
                    } else {
                        rils_frontend::standard_library::builtin_member_type(
                            &receiver,
                            rils_builtins::native_member(symbol)?.name,
                        )?
                    }
                }
            };
            Some(signature)
        }
    }
    fn description(&self) -> String {
        "<bound builtin method>".into()
    }
    fn visit_values(&self, visit: &mut dyn FnMut(&Value)) {
        visit(&self.receiver);
    }
}
impl CallTarget for TraitMethodSelector {
    fn capability(&self) -> CallableKind {
        CallableKind::Shared
    }
    fn signature(&self) -> Option<Type> {
        let generic_self = Type::Variable("Self".into());
        let env = self.environment.borrow();
        let declarations = env.declaration_types();
        let target = self
            .target
            .as_ref()
            .unwrap_or(&generic_self)
            .substitute(&env.type_bindings());
        let required = self.trait_name.substitute(&env.type_bindings());
        let signature = declarations.trait_member_type(&required, &target, &self.method_name)?;
        Some(declarations.resolve_canonical(&signature))
    }
    fn description(&self) -> String {
        format!("<trait method {}::{}>", self.trait_name, self.method_name)
    }
}
fn function_type(function: &crate::value::UserFunction) -> Type {
    let mut bindings = function.closure.borrow().type_bindings();
    for parameter in &function.generic_parameters {
        bindings.remove(&parameter.name);
    }
    Type::function(
        function
            .parameters
            .iter()
            .map(|parameter| parameter.type_annotation.clone().unwrap_or(Type::Unknown))
            .collect(),
        function
            .return_type
            .clone()
            .or_else(|| {
                let Type::Function { return_type, .. } = function
                    .typeck_results
                    .as_ref()?
                    .function_signature(function.body.span)?
                else {
                    return None;
                };
                Some(return_type.as_ref().clone())
            })
            .unwrap_or(Type::Unknown),
    )
    .substitute(&bindings)
}
