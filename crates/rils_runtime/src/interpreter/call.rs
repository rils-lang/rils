use super::execution::anchored_environment;
use super::*;

mod builtin_impl;
mod defaults;
mod helpers;
mod host;
mod member;
pub(super) use member::{borrow_temporary_receiver, take_struct_field};
mod native_trait;
pub(super) mod path;
mod trait_defaults;
mod trait_member;
mod user_function;
mod variant;

pub(super) use builtin_impl::BuiltinImplKey;
pub(super) use helpers::{builtin_runtime_member, select_method};
use helpers::{validate_native_arguments, validate_native_return};
pub(super) use trait_defaults::{BuiltinDefaultKey, builtin_default_receiver};

fn clone_method() -> BuiltinMethod {
    BuiltinMethod::Native(
        rils_builtins::builtin_member("Clone", "clone")
            .and_then(|member| member.native_symbol)
            .expect("Clone::clone exports a native symbol"),
    )
}

impl Interpreter {
    pub(super) fn call_owned(
        &mut self,
        callee: Value,
        arguments: Vec<Value>,
        span: Span,
        environment: EnvironmentRef,
    ) -> Result<Value, RuntimeError> {
        self.call_owned_with_type(callee, arguments, span, environment, None)
    }

    pub(super) fn call_owned_with_type(
        &mut self,
        callee: Value,
        arguments: Vec<Value>,
        span: Span,
        environment: EnvironmentRef,
        expected: Option<&Type>,
    ) -> Result<Value, RuntimeError> {
        if let Some(function) = callee.as_callable::<crate::value::HostFunction>() {
            return self.call_host(&function, arguments, span);
        }
        if let Some(selector) = callee.as_callable::<TraitMethodSelector>()
            && selector.trait_name != Type::Unknown
            && selector
                .environment
                .borrow()
                .declaration_types()
                .trait_receiver_mode(&selector.trait_name, &selector.method_name)
                .is_none()
        {
            return self.call_receiverless_trait_selector(
                &selector,
                arguments,
                span,
                environment,
                expected,
            );
        }
        if let Some(function) = callee.as_callable::<crate::value::NativeFunction>()
            && let NativeFunctionBody::Symbol(symbol) = function.body
            && let Some(dst_name) = symbol
                .strip_prefix("core::integer::")
                .and_then(|rest| rest.strip_suffix("::try_from"))
            && let [arg] = arguments.as_slice()
            && let Some(Type::Float(float_kind)) = Type::of_value(arg)
        {
            let suffix = match float_kind {
                crate::types::FloatType::F32 => "try_from_f32",
                crate::types::FloatType::F64 => "try_from_f64",
            };
            let target_symbol = format!("core::integer::{dst_name}::{suffix}");
            return if crate::runtime_builtins::requires_owned_native_call(&target_symbol) {
                self.call_native_owned_symbol(
                    &target_symbol,
                    arguments,
                    expected,
                    span,
                    environment,
                )
            } else {
                self.call_native_symbol(&target_symbol, &arguments, span)
            };
        }
        if let Some(selector) = callee.as_callable::<TraitMethodSelector>()
            && let Some(receiver) = arguments.first()
            && let Some(function) =
                self.selected_source_trait_function(&selector, receiver, span)?
        {
            return self.call_user_function_with_types(function, arguments, span, expected, &[]);
        }
        if let Some(symbol) = native_trait::owned_symbol(&callee, &arguments, span)? {
            return self.call_native_owned_symbol(symbol, arguments, expected, span, environment);
        }
        if let Some(selector) = callee.as_callable::<TraitMethodSelector>()
            && let Some(receiver) = arguments.first()
            && let Some(function) =
                self.selected_builtin_impl_function(&selector, receiver, span)?
        {
            return self.call_user_function_with_types(function, arguments, span, expected, &[]);
        }
        if let Some(method) = callee.as_callable::<crate::value::BuiltinBoundMethod>()
            && matches!(method.method, BuiltinMethod::Native(symbol) if crate::runtime_builtins::requires_owned_native_call(symbol))
        {
            drop(callee);
            let method = Rc::try_unwrap(method)
                .map_err(|_| RuntimeError::new("native method receiver is shared", span))?;
            let BuiltinMethod::Native(symbol) = method.method;
            let receiver = Rc::try_unwrap(method.receiver)
                .map_err(|_| RuntimeError::new("native method receiver is shared", span))?;
            let mut values = Vec::with_capacity(arguments.len() + 1);
            values.push(receiver);
            values.extend(arguments);
            return self.call_native_owned_symbol(symbol, values, expected, span, environment);
        }
        if let Some(function) = callee.as_callable::<crate::value::NativeFunction>()
            && let NativeFunctionBody::Symbol(symbol) = function.body
            && crate::runtime_builtins::requires_owned_native_call(symbol)
        {
            check_arity(
                function.name,
                function.min_arity,
                function.max_arity,
                arguments.len(),
                span,
            )?;
            validate_native_arguments(function.signature.as_ref(), &arguments, span)?;
            let value =
                self.call_native_owned_symbol(symbol, arguments, expected, span, environment)?;
            return validate_native_return(function.signature.as_ref(), value, span, function.name);
        }
        if let Some(function) = callee.as_callable::<crate::value::NativeFunction>()
            && let NativeFunctionBody::RustOwned(callback) = function.body
        {
            let native_context = crate::runtime_builtins::NativeOwnedContext::from_environment(
                &environment.borrow(),
            );
            check_arity(
                function.name,
                function.min_arity,
                function.max_arity,
                arguments.len(),
                span,
            )?;
            validate_native_arguments(function.signature.as_ref(), &arguments, span)?;
            let value = callback(arguments, &native_context, expected)
                .map_err(|message| RuntimeError::new(message, span))?;
            return validate_native_return(function.signature.as_ref(), value, span, function.name);
        }
        match callee {
            callable_value
                if callable_value
                    .as_callable::<crate::value::BoundMethod>()
                    .is_some() =>
            {
                let method = callable_value
                    .into_callable::<crate::value::BoundMethod>()
                    .expect("checked call target");
                {
                    let (function, receiver) = match Rc::try_unwrap(method) {
                        Ok(method) => {
                            let receiver = Rc::try_unwrap(method.receiver)
                                .or_else(|value| {
                                    if value.is_copy() {
                                        value.clone_owned()
                                    } else {
                                        Err("cannot consume a shared method receiver".into())
                                    }
                                })
                                .map_err(|message| RuntimeError::new(message, span))?;
                            (method.function, receiver)
                        }
                        Err(method) if method.receiver.is_copy() => (
                            method.function.clone(),
                            method
                                .receiver
                                .clone_owned()
                                .map_err(|message| RuntimeError::new(message, span))?,
                        ),
                        Err(_) => {
                            return Err(RuntimeError::new(
                                "cannot consume a shared method receiver",
                                span,
                            ));
                        }
                    };
                    let mut values = Vec::with_capacity(arguments.len() + 1);
                    values.push(receiver);
                    values.extend(arguments);
                    return self.call_user_function_with_types(
                        function,
                        values,
                        span,
                        expected,
                        &[],
                    );
                }
            }
            callable_value
                if callable_value
                    .as_callable::<crate::value::UserFunction>()
                    .is_some() =>
            {
                let function = callable_value
                    .into_callable::<crate::value::UserFunction>()
                    .expect("checked call target");
                return self.call_user_function_with_types(
                    function,
                    arguments,
                    span,
                    expected,
                    &[],
                );
            }
            callable_value
                if callable_value
                    .as_callable::<crate::value::VariantConstructor>()
                    .is_some() =>
            {
                let constructor = callable_value
                    .into_callable::<crate::value::VariantConstructor>()
                    .expect("checked call target");
                {
                    return self.construct_tuple_variant(constructor, arguments, span, None);
                }
            }
            _ => {}
        }
        self.call(callee, &arguments, span)
    }

    pub(super) fn call(
        &mut self,
        callee: Value,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, RuntimeError> {
        if let Some(function) = callee.as_callable::<crate::value::UserFunction>() {
            return self.call_user_function(function, arguments.to_vec(), span);
        }
        self.call_non_user(callee, arguments, span)
    }

    fn call_non_user(
        &mut self,
        callee: Value,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, RuntimeError> {
        match callee {
            callable_value
                if callable_value
                    .as_callable::<crate::value::NativeFunction>()
                    .is_some() =>
            {
                let function = callable_value
                    .into_callable::<crate::value::NativeFunction>()
                    .expect("checked call target");
                {
                    check_arity(
                        function.name,
                        function.min_arity,
                        function.max_arity,
                        arguments.len(),
                        span,
                    )?;
                    validate_native_arguments(function.signature.as_ref(), arguments, span)?;
                    let value = match function.body {
                        NativeFunctionBody::Rust(callback) => callback(arguments)
                            .map_err(|message| RuntimeError::new(message, span))?,
                        NativeFunctionBody::RustOwned(callback) => {
                            let owned = arguments
                                .iter()
                                .map(Value::clone_owned)
                                .collect::<Result<Vec<_>, _>>()
                                .map_err(|message| RuntimeError::new(message, span))?;
                            let context =
                                crate::runtime_builtins::NativeOwnedContext::from_environment(
                                    &self.globals.borrow(),
                                );
                            callback(owned, &context, None)
                                .map_err(|message| RuntimeError::new(message, span))?
                        }
                        NativeFunctionBody::Symbol(symbol) => {
                            self.call_native_symbol(symbol, arguments, span)?
                        }
                    };
                    validate_native_return(function.signature.as_ref(), value, span, function.name)
                }
            }
            callable_value
                if callable_value
                    .as_callable::<crate::value::HostFunction>()
                    .is_some() =>
            {
                let function = callable_value
                    .into_callable::<crate::value::HostFunction>()
                    .expect("checked call target");
                self.call_host(&function, arguments.to_vec(), span)
            }
            callable_value
                if callable_value
                    .as_callable::<crate::value::HostBoundMethod>()
                    .is_some() =>
            {
                let method = callable_value
                    .into_callable::<crate::value::HostBoundMethod>()
                    .expect("checked call target");
                {
                    check_arity(
                        &method.function.name,
                        method.function.min_arity,
                        method.function.max_arity,
                        arguments.len(),
                        span,
                    )?;
                    let mut method_arguments = Vec::with_capacity(arguments.len() + 1);
                    method_arguments.push((*method.receiver).clone());
                    method_arguments.extend_from_slice(arguments);
                    validate_native_arguments(method.function.signature.as_ref(), arguments, span)?;
                    let value = (method.function.function)(method_arguments)
                        .map_err(|message| RuntimeError::new(message, span))?;
                    validate_native_return(
                        method.function.signature.as_ref(),
                        value,
                        span,
                        &method.function.name,
                    )
                }
            }
            callable_value
                if callable_value
                    .as_callable::<crate::value::UserFunction>()
                    .is_some() =>
            {
                unreachable!("user functions use the call fast path")
            }
            callable_value
                if callable_value
                    .as_callable::<crate::value::BoundMethod>()
                    .is_some() =>
            {
                let method = callable_value
                    .into_callable::<crate::value::BoundMethod>()
                    .expect("checked call target");
                {
                    let mut method_arguments = Vec::with_capacity(arguments.len() + 1);
                    method_arguments.push((*method.receiver).clone());
                    method_arguments.extend_from_slice(arguments);
                    self.call(
                        Value::from_callable(method.function.clone()),
                        &method_arguments,
                        span,
                    )
                }
            }
            callable_value
                if callable_value
                    .as_callable::<crate::value::BuiltinBoundMethod>()
                    .is_some() =>
            {
                let method = callable_value
                    .into_callable::<crate::value::BuiltinBoundMethod>()
                    .expect("checked call target");
                self.call_builtin_method(&method, arguments, span)
            }
            callable_value
                if callable_value
                    .as_callable::<crate::value::TraitMethodSelector>()
                    .is_some() =>
            {
                let selector = callable_value
                    .into_callable::<crate::value::TraitMethodSelector>()
                    .expect("checked call target");
                if selector
                    .environment
                    .borrow()
                    .declaration_types()
                    .trait_receiver_mode(&selector.trait_name, &selector.method_name)
                    .is_none()
                {
                    let owned = arguments
                        .iter()
                        .map(Value::clone_owned)
                        .collect::<Result<Vec<_>, _>>()
                        .map_err(|message| RuntimeError::new(message, span))?;
                    return self.call_receiverless_trait_selector(
                        &selector,
                        owned,
                        span,
                        selector.environment.clone(),
                        None,
                    );
                }
                let selector_trait_name = match &selector.trait_name {
                    Type::Named { name, .. } => name.clone(),
                    other => other.to_string(),
                };
                let builtin_trait =
                    rils_frontend::standard_library::builtin_trait_name(&selector_trait_name);
                {
                    if builtin_trait == Some("Default") && selector.method_name == "default" {
                        check_arity("Default::default", 0, 0, arguments.len(), span)?;
                        let target = selector.target.as_ref().ok_or_else(|| {
                        RuntimeError::new(
                            "`Default::default()` requires a type context; use `<Type as Default>::default()`",
                            span,
                        )
                    })?;
                        let target = expand_type_aliases(target, &selector.environment, span)?;
                        return self.default_value(&target, &selector.environment, span);
                    }
                    check_arity(
                        &format!("{}::{}", selector_trait_name, selector.method_name),
                        1,
                        usize::MAX,
                        arguments.len(),
                        span,
                    )?;
                    let receiver = arguments.first().expect("arity checked");
                    let method = self.bind_qualified_trait_method(&selector, receiver, span)?;
                    self.call(method, &arguments[1..], span)
                }
            }
            callable_value
                if callable_value
                    .as_callable::<crate::value::VariantConstructor>()
                    .is_some() =>
            {
                let constructor = callable_value
                    .into_callable::<crate::value::VariantConstructor>()
                    .expect("checked call target");
                self.construct_tuple_variant(constructor, arguments.to_vec(), span, None)
            }
            value => Err(RuntimeError::new(
                format!("{} is not callable", value.type_name()),
                span,
            )),
        }
    }

    pub(super) fn resolve_path(
        &self,
        segments: &[String],
        environment: &EnvironmentRef,
        span: Span,
    ) -> Result<Value, RuntimeError> {
        if let Some((owner, name)) = environment.borrow().data_owner(&segments.join("::"))
            && let Some(scope) = Environment::resolve_module_environment(environment, &owner)
        {
            return super::evaluation::take_variable(&scope, &name, span);
        }
        if segments.len() > 1
            && environment
                .borrow()
                .is_direct_module_let(&segments.join("::"))
        {
            let name = segments.last().expect("qualified path");
            let owner = Environment::current_module(environment)
                .unwrap_or_else(|| Environment::root(environment));
            if !owner.borrow().contains_local(name) {
                return Err(RuntimeError::new(
                    format!("module binding `{name}` was read before initialization"),
                    span,
                ));
            }
            return super::evaluation::take_variable(&owner, name, span);
        }
        let caller = environment.clone();
        let (environment, segments) = anchored_environment(segments, environment, span)?;
        if let [owner, member] = segments
            && let Some(target) = environment.borrow().type_bindings().get(owner).cloned()
        {
            let candidates = environment
                .borrow()
                .generic_member_candidates(&Type::Variable(owner.clone()), member);
            if let [(Type::Named { name, arguments }, _)] = candidates.as_slice() {
                return path::resolve_qualified_path(
                    &target,
                    name,
                    arguments,
                    member,
                    &environment,
                    span,
                );
            }
            return path::resolve_bound_type_path(&target, member, &environment, span);
        }
        let Some(first) = segments.first() else {
            return Err(RuntimeError::new("empty path", span));
        };
        let mut base = environment
            .borrow()
            .binding(first)
            .ok_or_else(|| RuntimeError::new(format!("undefined name `{first}`"), span))?;
        let mut owner_environment = environment.clone();
        let mut index = 1;
        loop {
            let crate::value::Binding::Declaration(crate::value::Declaration::Module(module)) =
                base.clone()
            else {
                break;
            };
            if index == segments.len() {
                return base
                    .into_value()
                    .map_err(|message| RuntimeError::new(message, span));
            }
            let segment = &segments[index];
            if !module.public.borrow().contains(segment)
                && !Environment::is_within(&caller, &module.members)
                && !module
                    .members
                    .borrow()
                    .scoped_member_visible(segment, &caller.borrow())
            {
                return Err(RuntimeError::new(
                    format!("module `{}` has no public member `{segment}`", module.name),
                    span,
                ));
            }
            owner_environment = module.members.clone();
            let next = module
                .members
                .borrow()
                .local_binding(segment)
                .ok_or_else(|| {
                    RuntimeError::new(
                        format!("module `{}` is missing member `{segment}`", module.name),
                        span,
                    )
                })?;
            base = next;
            index += 1;
        }
        if index == segments.len() {
            return base
                .into_value()
                .map_err(|message| RuntimeError::new(message, span));
        }
        if index + 1 != segments.len() {
            return Err(RuntimeError::new(
                format!("unsupported path `{}`", segments.join("::")),
                span,
            ));
        }
        let target = owner_environment
            .borrow()
            .resolve_declaration_type(&Type::named(segments[..index].join("::")));
        path::resolve_associated_path(
            base.into_declaration()
                .ok_or_else(|| RuntimeError::new("associated path requires a declaration", span))?,
            &target,
            &segments[index],
            environment,
            owner_environment,
            span,
        )
    }

    pub(super) fn resolve_qualified_path(
        &self,
        target: &Type,
        trait_name: &str,
        trait_arguments: &[Type],
        member: &str,
        environment: &EnvironmentRef,
        span: Span,
    ) -> Result<Value, RuntimeError> {
        let value = path::resolve_qualified_path(
            target,
            trait_name,
            trait_arguments,
            member,
            environment,
            span,
        )?;
        if let Some(function) = value.as_callable::<UserFunction>()
            && function.owner_type.is_some()
        {
            let target = expand_type_aliases(
                &target.substitute(&environment.borrow().type_bindings()),
                environment,
                span,
            )?;
            if matches!(target, Type::Named { .. }) {
                return self.specialize_user_function(
                    function,
                    Some(&target),
                    &[],
                    environment,
                    span,
                );
            }
        }
        Ok(value)
    }

    fn call_receiverless_trait_selector(
        &mut self,
        selector: &TraitMethodSelector,
        arguments: Vec<Value>,
        span: Span,
        environment: EnvironmentRef,
        expected: Option<&Type>,
    ) -> Result<Value, RuntimeError> {
        let selector_trait_name = match &selector.trait_name {
            Type::Named { name, .. } => name.clone(),
            other => other.to_string(),
        };
        let builtin_trait =
            rils_frontend::standard_library::builtin_trait_name(&selector_trait_name);
        if builtin_trait == Some("Default") && selector.method_name == "default" {
            check_arity("Default::default", 0, 0, arguments.len(), span)?;
            let target = selector
                .target
                .as_ref()
                .or(expected)
                .ok_or_else(|| {
                    RuntimeError::new(
                        "`Default::default()` requires a type context; use `<Type as Default>::default()`",
                        span,
                    )
                })?;
            let target = expand_type_aliases(target, &selector.environment, span)?;
            return self.default_value(&target, &selector.environment, span);
        }
        let declarations = selector.environment.borrow().declaration_types();
        let mut target = match &selector.target {
            Some(target) => {
                let bindings = selector.environment.borrow().type_bindings();
                Some(target.substitute(&bindings))
            }
            None => expected.map(|ty| {
                if matches!(builtin_trait, Some("TryFrom" | "FromStr"))
                    && let Type::Result(ok, _) = ty
                {
                    ok.as_ref().clone()
                } else {
                    ty.clone()
                }
            }),
        };
        if let (
            Some(Type::Named {
                name: target_name,
                arguments: target_args,
            }),
            Some(expected_ty),
        ) = (&target, expected)
            && target_args.is_empty()
        {
            let expected_target = if matches!(builtin_trait, Some("TryFrom" | "FromStr"))
                && let Type::Result(ok, _) = expected_ty
            {
                ok.as_ref()
            } else {
                expected_ty
            };
            if let Type::Named {
                name: exp_name,
                arguments: exp_args,
            } = expected_target
                && !exp_args.is_empty()
                && (exp_name == target_name
                    || rils_frontend::standard_library::builtin_owner_name(expected_target)
                        == rils_frontend::standard_library::builtin_owner_name(
                            target.as_ref().expect("target"),
                        ))
            {
                target = Some(expected_target.clone());
            }
        }
        let Some(mut target) = target else {
            return Err(RuntimeError::new(
                format!(
                    "`{}::{}` requires a concrete target type context",
                    selector_trait_name, selector.method_name
                ),
                span,
            ));
        };
        if let Type::Named {
            name: owner_name,
            arguments: owner_args,
        } = &mut target
            && owner_args.is_empty()
        {
            if let Some(params) = declarations.type_parameter_names(owner_name) {
                owner_args.extend(
                    params
                        .into_iter()
                        .map(|p| Type::Variable(format!("#owner:{owner_name}:{p}"))),
                );
            } else if let Some(builtin) =
                rils_frontend::standard_library::builtin_named_declaration(owner_name)
            {
                owner_args.extend(
                    builtin
                        .type_parameters
                        .iter()
                        .map(|p| Type::Variable(format!("#owner:{owner_name}:{p}"))),
                );
            }
        }
        if selector.trait_name == Type::Unknown
            && let Some((implementation, None)) =
                declarations.builtin_impl_method(&target, None, &selector.method_name)
        {
            let function =
                self.builtin_impl_function(implementation, &target, None, &selector.method_name)?;
            return self.call_user_function_with_types(function, arguments, span, expected, &[]);
        }
        let arg_types = arguments
            .iter()
            .map(|value| Type::of_value(value).unwrap_or(Type::Unknown))
            .collect::<Vec<_>>();
        let has_concrete_trait_args = matches!(
            &selector.trait_name,
            Type::Named { arguments, .. }
                if !arguments.is_empty() && arguments.iter().all(Type::is_concrete_type)
        );
        let (resolved_target, resolved_trait) = if has_concrete_trait_args
            && target.is_concrete_type()
        {
            (target, declarations.resolve_canonical(&selector.trait_name))
        } else {
            let candidates = declarations
                .associated_trait_call_candidates(&target, &selector.method_name, &arg_types, expected)
                .into_iter()
                .filter(|(_, candidate_trait, _)| {
                    matches!(candidate_trait, Type::Named { name, .. } if name == &selector_trait_name
                        || rils_frontend::standard_library::builtin_trait_name(name).is_some_and(|l| {
                            builtin_trait == Some(l)
                        }))
                })
                .collect::<Vec<_>>();
            match candidates.as_slice() {
                [(resolved_target, resolved_trait, _)] => {
                    (resolved_target.clone(), resolved_trait.clone())
                }
                [] => {
                    return Err(RuntimeError::new(
                        format!(
                            "type `{target}` does not implement `{}::{}` for arguments",
                            selector_trait_name, selector.method_name
                        ),
                        span,
                    ));
                }
                _ => {
                    return Err(RuntimeError::new(
                        format!(
                            "`{}::{}` is ambiguous for `{target}`; use a qualified trait path",
                            selector_trait_name, selector.method_name
                        ),
                        span,
                    ));
                }
            }
        };
        if let Some(function) = selector.environment.borrow().source_trait_method(
            &resolved_target,
            &resolved_trait,
            &selector.method_name,
        ) {
            return self.call_user_function_with_types(function, arguments, span, expected, &[]);
        }
        if let Some((implementation, None)) = declarations.builtin_impl_method(
            &resolved_target,
            Some(&resolved_trait),
            &selector.method_name,
        ) {
            let function = self.builtin_impl_function(
                implementation,
                &resolved_target,
                Some(&resolved_trait),
                &selector.method_name,
            )?;
            return self.call_user_function_with_types(function, arguments, span, expected, &[]);
        }
        if let Some(value) = self.call_numeric_conversion(
            &resolved_target,
            &resolved_trait,
            &selector.method_name,
            &arguments,
            span,
            &environment,
        )? {
            return Ok(value);
        }
        if let Some(trait_name) = builtin_trait
            && let Some(member) = rils_frontend::standard_library::builtin_trait_member_for_type(
                &resolved_target,
                trait_name,
                &selector.method_name,
            )
            && let Some(symbol) = member.native_symbol
        {
            if member.native_bridge {
                return self.call_native_owned_symbol(
                    symbol,
                    arguments,
                    expected,
                    span,
                    environment,
                );
            }
            return self.call_native_symbol(symbol, &arguments, span);
        }
        Err(RuntimeError::new(
            format!(
                "type `{resolved_target}` does not implement `{resolved_trait}::{}`",
                selector.method_name
            ),
            span,
        ))
    }

    fn call_numeric_conversion(
        &mut self,
        target: &Type,
        required: &Type,
        member: &str,
        arguments: &[Value],
        span: Span,
        environment: &EnvironmentRef,
    ) -> Result<Option<Value>, RuntimeError> {
        let Type::Named {
            name,
            arguments: trait_args,
        } = required
        else {
            return Ok(None);
        };
        let [source] = trait_args.as_slice() else {
            return Ok(None);
        };
        let [arg] = arguments else {
            return Ok(None);
        };
        let Some(trait_name) = rils_frontend::standard_library::builtin_trait_name(name) else {
            return Ok(None);
        };
        if trait_name == "From"
            && member == "from"
            && rils_builtins::numeric_from_supported(target, source)
        {
            return match (target, source) {
                (Type::Integer(dst), Type::Integer(_)) => {
                    crate::numeric::cast_integer(arg.clone(), *dst)
                        .map(Some)
                        .map_err(|message| RuntimeError::new(message, span))
                }
                (Type::Float(crate::types::FloatType::F32), Type::Integer(_)) => self
                    .call_native_owned_symbol(
                        "core::integer::to_f32",
                        arguments.to_vec(),
                        Some(target),
                        span,
                        environment.clone(),
                    )
                    .map(Some),
                (Type::Float(crate::types::FloatType::F64), Type::Integer(_)) => self
                    .call_native_owned_symbol(
                        "core::integer::to_f64",
                        arguments.to_vec(),
                        Some(target),
                        span,
                        environment.clone(),
                    )
                    .map(Some),
                (
                    Type::Float(crate::types::FloatType::F64),
                    Type::Float(crate::types::FloatType::F32),
                ) => self
                    .call_native_owned_symbol(
                        "core::float::to_f64",
                        arguments.to_vec(),
                        Some(target),
                        span,
                        environment.clone(),
                    )
                    .map(Some),
                (Type::Integer(dst), Type::Bool) => {
                    let b = arg.get_cloned::<bool>().map_err(|_| {
                        RuntimeError::new("expected `bool` for integer `From<bool>`", span)
                    })?;
                    let value = match *dst {
                        crate::types::IntegerType::I8 => {
                            Value::from(crate::numeric::native_i8(i8::from(b)))
                        }
                        crate::types::IntegerType::I16 => {
                            Value::from(crate::numeric::native_i16(i16::from(b)))
                        }
                        crate::types::IntegerType::I32 => {
                            Value::from(crate::numeric::native_i32(i32::from(b)))
                        }
                        crate::types::IntegerType::I64 => {
                            Value::from(crate::numeric::native_i64(i64::from(b)))
                        }
                        crate::types::IntegerType::I128 => {
                            Value::from(crate::numeric::native_i128(i128::from(b)))
                        }
                        crate::types::IntegerType::Isize => {
                            Value::from(crate::numeric::native_isize(isize::from(b)))
                        }
                        crate::types::IntegerType::U8 => {
                            Value::from(crate::numeric::native_u8(u8::from(b)))
                        }
                        crate::types::IntegerType::U16 => {
                            Value::from(crate::numeric::native_u16(u16::from(b)))
                        }
                        crate::types::IntegerType::U32 => {
                            Value::from(crate::numeric::native_u32(u32::from(b)))
                        }
                        crate::types::IntegerType::U64 => {
                            Value::from(crate::numeric::native_u64(u64::from(b)))
                        }
                        crate::types::IntegerType::U128 => {
                            Value::from(crate::numeric::native_u128(u128::from(b)))
                        }
                        crate::types::IntegerType::Usize => {
                            Value::from(crate::numeric::native_usize(usize::from(b)))
                        }
                    };
                    Ok(Some(value))
                }
                _ => Ok(None),
            };
        }
        if trait_name == "TryFrom"
            && member == "try_from"
            && rils_builtins::numeric_try_from_error(target, source).is_some()
            && let Type::Integer(dst) = target
        {
            let suffix = match source {
                Type::Integer(_) => "try_from",
                Type::Float(crate::types::FloatType::F32) => "try_from_f32",
                Type::Float(crate::types::FloatType::F64) => "try_from_f64",
                _ => return Ok(None),
            };
            let symbol = format!("core::integer::{}::{suffix}", dst.name());
            return if crate::runtime_builtins::requires_owned_native_call(&symbol) {
                self.call_native_owned_symbol(
                    &symbol,
                    arguments.to_vec(),
                    None,
                    span,
                    environment.clone(),
                )
                .map(Some)
            } else {
                self.call_native_symbol(&symbol, arguments, span).map(Some)
            };
        }
        Ok(None)
    }

    pub(super) fn resolve_member(
        &self,
        object: Value,
        field: &FieldAccess<'_>,
        span: Span,
    ) -> Result<Value, RuntimeError> {
        let name = field.name;
        if let Some(member) = member::resolve_numeric_member(&object, name) {
            return Ok(member);
        }
        if let Some(member) = member::resolve_host_or_builtin_member(&object, name, span)? {
            return Ok(member);
        }
        if let Some(member) = self.bind_builtin_default(&object, name) {
            return Ok(member);
        }
        if let Value::Dynamic(payload) = &object
            && let Some(index) = self
                .field_index(field, payload.descriptor().layout())
                .map_err(|e| RuntimeError::new(e, span))?
        {
            return member::take_struct_field(payload, index, span);
        }
        if let Some(member) = self.bind_builtin_impl(&object, name, &self.globals, span)? {
            return Ok(member);
        }
        if let Value::Dynamic(payload) = &object
            && let Some(crate::value::Declaration::StructType(definition)) =
                rils_execution::value::native_instance::definition(payload)
        {
            return member::bind_rils_method(
                object,
                &definition.methods,
                &definition.trait_methods,
                &definition.name,
                name,
                span,
            );
        }
        if let Value::Dynamic(payload) = &object
            && let Some(crate::value::Declaration::EnumType(definition)) =
                rils_execution::value::native_instance::definition(payload)
        {
            return member::bind_rils_method(
                object,
                &definition.methods,
                &definition.trait_methods,
                &definition.name,
                name,
                span,
            );
        }
        match &object {
            __reference_value if __reference_value.as_reference().is_some() => {
                let reference = __reference_value
                    .as_reference()
                    .expect("checked reference handle");
                {
                    if let Some(projected) = reference
                        .project_native_field_with(|layout| self.field_index(field, layout))
                        .map_err(|message| RuntimeError::new(message, span))?
                    {
                        return projected
                            .copy_native()
                            .map_err(|message| RuntimeError::new(message, span))?
                            .ok_or_else(|| {
                                RuntimeError::new("projected field has no native storage", span)
                            });
                    }
                    if let Some(definition) = reference
                        .native_type_definition()
                        .map_err(|message| RuntimeError::new(message, span))?
                    {
                        match definition {
                            crate::value::Declaration::StructType(definition) => {
                                return member::bind_rils_method(
                                    object.clone(),
                                    &definition.methods,
                                    &definition.trait_methods,
                                    &definition.name,
                                    name,
                                    span,
                                );
                            }
                            crate::value::Declaration::EnumType(definition) => {
                                return member::bind_rils_method(
                                    object.clone(),
                                    &definition.methods,
                                    &definition.trait_methods,
                                    &definition.name,
                                    name,
                                    span,
                                );
                            }
                            _ => unreachable!("native nominal declaration"),
                        }
                    }
                    if name == "clone" {
                        return Ok(Value::from_callable(Rc::new(BuiltinBoundMethod {
                            receiver: Rc::new(object.clone()),
                            method: clone_method(),
                        })));
                    }
                    Err(RuntimeError::new(
                        format!(
                            "{} has no member `{name}`",
                            helpers::receiver_type(&object)
                                .map_or_else(|| object.type_name(), |ty| ty.to_string())
                        ),
                        span,
                    ))
                }
            }

            _ if name == "clone" => Ok(Value::from_callable(Rc::new(BuiltinBoundMethod {
                receiver: Rc::new(object),
                method: clone_method(),
            }))),
            _ => Err(RuntimeError::new(
                format!("{} has no member `{name}`", object.type_name()),
                span,
            )),
        }
    }
}
