//! Bind declaration-owned implementation bodies as ordinary cached functions.
use super::*;

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub(in crate::interpreter) struct BuiltinImplKey {
    implementation: &'static str,
    target: Type,
    trait_type: Option<Type>,
    method: String,
}

type SelectedBuiltinImpl = (
    &'static str,
    Option<rils_builtins::ReceiverMode>,
    Option<Type>,
    Type,
);

fn selected_impl(
    object: &Value,
    required: Option<&Type>,
    name: &str,
    environment: &EnvironmentRef,
    span: Span,
) -> Result<Option<SelectedBuiltinImpl>, RuntimeError> {
    let Some(target) = Type::of_value(object) else {
        return Ok(None);
    };
    let resolver = environment.borrow().declaration_types();
    if required.is_none() && resolver.has_inherent_method(&target, name) {
        return Ok(None);
    }
    if required.is_none()
        && let Some(candidates) = resolver.member_candidates(&target, name)
        && candidates
            .iter()
            .filter(|(_, result)| *result == rils_frontend::semantic::TraitObligation::Satisfied)
            .count()
            > 1
    {
        return Err(RuntimeError::new(
            format!("method `{name}` is ambiguous for `{target}`; use a qualified trait call"),
            span,
        ));
    }
    if let Some((implementation, mode, trait_type)) =
        resolver.builtin_impl_method_with_trait(&target, required, name)
    {
        return Ok(Some((implementation, mode, trait_type, target)));
    }
    if let Type::Reference { mutable, inner } = &target
        && let Some((implementation, mode, trait_type)) =
            resolver.builtin_impl_method_with_trait(inner, required, name)
        && matches!(
            (mode, *mutable),
            (Some(rils_builtins::ReceiverMode::Shared), _)
                | (Some(rils_builtins::ReceiverMode::Mutable), true)
        )
    {
        return Ok(Some((implementation, mode, trait_type, (**inner).clone())));
    }
    // Low-level native descriptors may supply trait methods without a source
    // impl. Evidence is derived from the trait's required methods, not its name.
    if rils_execution::value::native_instance::value_definition(object)
        .map_err(|message| RuntimeError::new(message, span))?
        .is_some()
    {
        return Ok(None);
    }
    let required = required.map(|required| resolver.resolve_canonical(required));
    if matches!(&required, Some(Type::Named { name, .. }) if resolver.is_declared_type(name)) {
        // The registry has no caller scope. Do not reinterpret a source trait
        // that shadows a standard-library short name as the built-in trait.
        return Ok(None);
    }
    if let Some((implementation, mode)) = rils_frontend::builtin_impl_method_with(
        &target,
        required.as_ref(),
        name,
        |actual, bound| {
            resolver.trait_obligation(actual, bound)
                == rils_frontend::semantic::TraitObligation::Satisfied
                || (actual == &target
                    && object.as_reference().is_none()
                    && crate::value::native_ops::has_registered_trait_methods(object, bound))
        },
    ) {
        let trait_type =
            required.or_else(|| rils_frontend::builtin_impl_trait(implementation, &target));
        return Ok(Some((implementation, mode, trait_type, target)));
    }
    Ok(None)
}

impl Interpreter {
    pub(in crate::interpreter) fn builtin_impl_receiver(
        &self,
        target: &Type,
        name: &str,
        environment: &EnvironmentRef,
    ) -> Option<rils_builtins::ReceiverMode> {
        let resolver = environment.borrow().declaration_types();
        if let Some((_, mode)) = resolver.builtin_impl_method(target, None, name) {
            return mode;
        }
        if rils_frontend::builtin_impls()
            .iter()
            .any(|declaration| declaration.methods.iter().any(|method| method.name == name))
        {
            return resolver.member_receiver_mode(target, name, None);
        }
        None
    }

    pub(super) fn bind_builtin_impl(
        &self,
        object: &Value,
        name: &str,
        environment: &EnvironmentRef,
        span: Span,
    ) -> Result<Option<Value>, RuntimeError> {
        let Some((implementation, Some(mode), trait_type, impl_target)) =
            selected_impl(object, None, name, environment, span)?
        else {
            return Ok(None);
        };
        let receiver = prepare_builtin_impl_receiver(object, mode, name, span)?;
        let function =
            self.builtin_impl_function(implementation, &impl_target, trait_type.as_ref(), name)?;
        Ok(Some(Value::from_callable(Rc::new(BoundMethod {
            receiver: Rc::new(receiver),
            function,
        }))))
    }

    pub(super) fn selected_builtin_impl_function(
        &self,
        selector: &TraitMethodSelector,
        receiver: &Value,
        span: Span,
    ) -> Result<Option<Rc<UserFunction>>, RuntimeError> {
        let required = (selector.trait_name != Type::Unknown).then_some(&selector.trait_name);
        let Some((implementation, Some(mode), trait_type, impl_target)) = selected_impl(
            receiver,
            required,
            &selector.method_name,
            &selector.environment,
            span,
        )?
        else {
            return Ok(None);
        };
        if mode == rils_builtins::ReceiverMode::Mutable
            && receiver
                .as_reference()
                .is_some_and(|reference| !reference.mutable)
        {
            return Err(RuntimeError::new(
                format!("method `{}` requires `&mut self`", selector.method_name),
                span,
            ));
        }
        if let Some(expected) = &selector.target {
            let expected = expand_type_aliases(expected, &selector.environment, span)?;
            let bare_builtin = matches!(&expected, Type::Named { arguments, .. } if arguments.is_empty())
                && rils_frontend::standard_library::builtin_owner_name(&expected).is_some()
                && rils_frontend::standard_library::builtin_owner_name(&expected)
                    == rils_frontend::standard_library::builtin_owner_name(&impl_target);
            if !bare_builtin
                && !matches!(expected, Type::Variable(_) | Type::Unknown)
                && merge_types(&expected, &impl_target).is_none()
            {
                return Err(RuntimeError::new(
                    format!("qualified trait method expects `{expected}`, found `{impl_target}`"),
                    span,
                ));
            }
        }
        self.builtin_impl_function(
            implementation,
            &impl_target,
            trait_type.as_ref(),
            &selector.method_name,
        )
        .map(Some)
    }

    pub(super) fn builtin_impl_function(
        &self,
        implementation: &'static str,
        target: &Type,
        trait_type: Option<&Type>,
        name: &str,
    ) -> Result<Rc<UserFunction>, RuntimeError> {
        let key = BuiltinImplKey {
            implementation,
            target: target.clone(),
            trait_type: trait_type.cloned(),
            method: name.into(),
        };
        if let Some(function) = self.builtin_impl_functions.borrow().get(&key).cloned() {
            return Ok(function);
        }
        let method =
            rils_frontend::specialize_builtin_impl(implementation, target, trait_type, name)
                .expect("selected declaration method exists");
        let program = crate::ast::Program {
            statements: vec![crate::ast::Stmt::Function {
                visibility: crate::ast::Visibility::Private,
                attributes: Vec::new(),
                name: rils_frontend::builtin_impl_function_name(implementation, name),
                name_span: method.name_span,
                generic_parameters: method.generic_parameters,
                parameters: method.parameters,
                return_type: method.return_type,
                span: method.span,
                body: method.body,
            }],
            language_declaration_spans: Vec::new(),
            type_references: Vec::new(),
            macros: Vec::new(),
            generated_sources: Vec::new(),
        };
        let analysis = self.analyze_program(&program);
        let crate::ast::Stmt::Function {
            name,
            generic_parameters,
            parameters,
            return_type,
            body,
            ..
        } = &program.statements[0]
        else {
            unreachable!()
        };
        let function_body = Rc::new(body.clone());
        let ids = Rc::new(
            rils_frontend::semantic::ExpressionIdentityMap::allocate(&program, body.span.source)
                .for_cloned_block(body, &function_body),
        );
        let pattern_ids = Rc::new(
            rils_frontend::semantic::PatternIdentityMap::allocate(&program, body.span.source)
                .for_cloned_block(body, &function_body),
        );
        let function = Rc::new(UserFunction {
            invocation: Default::default(),
            owner_type: None,
            owner_parameter_count: 0,
            name: name.clone(),
            generic_parameters: generic_parameters.clone(),
            parameters: parameters.clone(),
            return_type: return_type.clone(),
            body: function_body,
            closure: self.globals.clone(),
            semantic_expression_ids: Some(ids),
            semantic_pattern_ids: Some(pattern_ids),
            typeck_results: Some(Rc::new(analysis.typeck_results)),
        });
        self.builtin_impl_functions
            .borrow_mut()
            .insert(key, function.clone());
        Ok(function)
    }
}

fn prepare_builtin_impl_receiver(
    object: &Value,
    mode: rils_builtins::ReceiverMode,
    name: &str,
    span: Span,
) -> Result<Value, RuntimeError> {
    if mode == rils_builtins::ReceiverMode::Mutable
        && object
            .as_reference()
            .is_some_and(|reference| !reference.mutable)
    {
        return Err(RuntimeError::new(
            format!("method `{name}` requires `&mut self`"),
            span,
        ));
    }
    Ok(match mode {
        rils_builtins::ReceiverMode::Shared if object.as_reference().is_none() => {
            borrow_temporary_receiver(object.clone(), false)
        }
        rils_builtins::ReceiverMode::Mutable if object.as_reference().is_none() => {
            borrow_temporary_receiver(object.clone(), true)
        }
        _ => object.clone(),
    })
}
