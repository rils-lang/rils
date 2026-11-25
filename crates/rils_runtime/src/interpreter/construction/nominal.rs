use super::*;

pub(in crate::interpreter) fn variant_constructor(
    path: &[String],
    environment: &EnvironmentRef,
    span: Span,
) -> Option<Rc<VariantConstructor>> {
    if let Ok(binding) = execution::resolve_visible_path(path, environment, span) {
        return match binding {
            crate::value::Binding::Value(value) => value.as_callable::<VariantConstructor>(),
            _ => None,
        };
    }
    let canonical = environment.borrow().resolved_variant_path(path)?;
    let (variant, owner) = canonical.split_last()?;
    let crate::value::Declaration::EnumType(definition) = environment
        .borrow()
        .canonical_declaration(&owner.join("::"))?
    else {
        return None;
    };
    Some(Rc::new(VariantConstructor {
        type_definition: definition,
        variant: variant.clone(),
        environment: environment.clone(),
    }))
}

pub(in crate::interpreter) fn seed_arguments(
    expected: Option<&Type>,
    name: &str,
    parameters: &[crate::ast::GenericParameter],
    bindings: &mut HashMap<String, Type>,
) {
    let arguments = match expected {
        Some(Type::Named {
            name: owner,
            arguments,
        }) if owner == name => Some(arguments.iter().collect::<Vec<_>>()),
        Some(ty) => rils_frontend::standard_library::builtin_type_arguments(ty)
            .filter(|(owner, _)| owner.path == name)
            .map(|(_, arguments)| arguments),
        None => None,
    };
    if let Some(arguments) = arguments {
        bindings.extend(
            parameters
                .iter()
                .zip(arguments)
                .map(|(parameter, argument)| (parameter.name.clone(), argument.clone())),
        );
    }
}

impl Interpreter {
    pub(in crate::interpreter) fn constructor_type(
        &self,
        expression: &Expr,
        environment: &EnvironmentRef,
    ) -> Result<Option<Type>, RuntimeError> {
        self.semantic_expression_ids
            .as_ref()
            .and_then(|ids| ids.get(expression))
            .and_then(|id| self.typeck_results.as_ref()?.expression_type(id))
            .map(|ty| {
                expand_resolved_type(
                    &ty.substitute(&environment.borrow().type_bindings()),
                    environment,
                    expression.span(),
                )
            })
            .transpose()
    }

    pub(in crate::interpreter) fn materialize_unit_constructor(
        &self,
        value: Value,
        expression: &Expr,
        environment: &EnvironmentRef,
    ) -> Result<Value, RuntimeError> {
        let Some(constructor) = value.as_callable::<crate::value::VariantConstructor>() else {
            return Ok(value);
        };
        if !constructor.type_definition.variants.iter().any(|variant| matches!(variant, EnumVariant::Unit { name, .. } if name == &constructor.variant)) {
            return Ok(value);
        }
        let span = expression.span();
        let expected = self.constructor_type(expression, environment)?;
        let mut substitutions =
            generic_substitutions(&constructor.type_definition.generic_parameters);
        seed_arguments(
            expected.as_ref(),
            &constructor.type_definition.name,
            &constructor.type_definition.generic_parameters,
            &mut substitutions,
        );
        let arguments = generic_arguments(
            &constructor.type_definition.generic_parameters,
            &substitutions,
        );
        let ty = variant_type(&constructor.type_definition.name, arguments);
        let context =
            crate::runtime_builtins::NativeOwnedContext::from_environment(&environment.borrow());
        context
            .storage()
            .construct_unit_variant(&ty, &constructor.variant)
            .map_err(|message| RuntimeError::new(message, span))
    }
}

pub(in crate::interpreter) fn variant_type(name: &str, arguments: Vec<Type>) -> Type {
    Type::from_builtin_name(name, &arguments).unwrap_or_else(|| Type::Named {
        name: name.into(),
        arguments,
    })
}
