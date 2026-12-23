use super::*;

pub(super) mod nominal;

impl Interpreter {
    pub(super) fn construct_record(
        &self,
        path: &[String],
        values: HashMap<String, Value>,
        expected: Option<&Type>,
        span: Span,
        environment: &EnvironmentRef,
    ) -> Result<Value, RuntimeError> {
        let direct = execution::resolve_visible_declaration(path, environment, span).ok();
        if let Some(crate::value::Declaration::StructType(definition)) = direct {
            let name = definition.name.as_str();
            if definition.opaque_native {
                return Err(RuntimeError::new(
                    format!("cannot construct opaque type `{name}` from fields"),
                    span,
                ));
            }
            let mut substitutions = generic_substitutions(&definition.generic_parameters);
            nominal::seed_arguments(
                expected,
                &definition.name,
                &definition.generic_parameters,
                &mut substitutions,
            );
            infer_named_fields(&definition.fields, &values, &mut substitutions, span, name)?;
            rils_frontend::semantic::infer_callable_generics(
                &definition.generic_parameters,
                &mut substitutions,
                |bound, known| {
                    environment
                        .borrow()
                        .resolve_declaration_type(&bound.substitute(known))
                },
            )
            .map_err(|message| RuntimeError::new(message, span))?;
            let field_templates = definition
                .fields
                .iter()
                .filter_map(|field| {
                    values
                        .get(&field.name)
                        .map(|value| (&field.type_annotation, value))
                })
                .collect::<Vec<_>>();
            validate_generic_bounds_with_templates(
                &definition.generic_parameters,
                &substitutions,
                &field_templates,
                environment,
                span,
            )?;
            let values = validate_named_fields(
                &definition.fields,
                values,
                span,
                name,
                &substitutions,
                environment,
            )?;
            let ty = Type::Named {
                name: definition.name.clone(),
                arguments: generic_arguments(&definition.generic_parameters, &substitutions),
            };
            let context = crate::runtime_builtins::NativeOwnedContext::from_environment(
                &environment.borrow(),
            );
            return context
                .storage()
                .construct_record(&ty, None, values)
                .map_err(|message| RuntimeError::new(message, span));
        }
        if let Some(constructor) = nominal::variant_constructor(path, environment, span) {
            let definition = &constructor.type_definition;
            let variant_name = &constructor.variant;
            let enum_name = &definition.name;
            let variant = definition
                .variants
                .iter()
                .find(|variant| enum_variant_name(variant) == variant_name)
                .ok_or_else(|| {
                    RuntimeError::new(
                        format!("enum `{enum_name}` has no variant `{variant_name}`"),
                        span,
                    )
                })?;
            let EnumVariant::Record { fields, .. } = variant else {
                return Err(RuntimeError::new(
                    format!("`{enum_name}::{variant_name}` is not a record variant"),
                    span,
                ));
            };
            let mut substitutions = generic_substitutions(&definition.generic_parameters);
            nominal::seed_arguments(
                expected,
                &definition.name,
                &definition.generic_parameters,
                &mut substitutions,
            );
            infer_named_fields(fields, &values, &mut substitutions, span, variant_name)?;
            rils_frontend::semantic::infer_callable_generics(
                &definition.generic_parameters,
                &mut substitutions,
                |bound, known| {
                    environment
                        .borrow()
                        .resolve_declaration_type(&bound.substitute(known))
                },
            )
            .map_err(|message| RuntimeError::new(message, span))?;
            let field_templates = fields
                .iter()
                .filter_map(|field| {
                    values
                        .get(&field.name)
                        .map(|value| (&field.type_annotation, value))
                })
                .collect::<Vec<_>>();
            validate_generic_bounds_with_templates(
                &definition.generic_parameters,
                &substitutions,
                &field_templates,
                environment,
                span,
            )?;
            let values = validate_named_fields(
                fields,
                values,
                span,
                variant_name,
                &substitutions,
                environment,
            )?;
            let ty = Type::Named {
                name: definition.name.clone(),
                arguments: generic_arguments(&definition.generic_parameters, &substitutions),
            };
            let context = crate::runtime_builtins::NativeOwnedContext::from_environment(
                &environment.borrow(),
            );
            return context
                .storage()
                .construct_record(&ty, Some(variant_name), values)
                .map_err(|message| RuntimeError::new(message, span));
        }
        Err(RuntimeError::new(
            format!("`{}` is not a record type or variant", path.join("::")),
            span,
        ))
    }

    pub(super) fn tick(&mut self, span: Span) -> Result<(), RuntimeError> {
        self.steps += 1;
        if self.steps > self.limits.max_steps {
            Err(RuntimeError::new(
                format!(
                    "execution exceeded the {} step limit",
                    self.limits.max_steps
                ),
                span,
            ))
        } else {
            Ok(())
        }
    }

    pub(super) fn condition_value(&self, value: &Value, span: Span) -> Result<bool, RuntimeError> {
        match Type::of_value(value) {
            Some(Type::Option(_)) => Err(RuntimeError::new(
                "Option cannot be used as a condition; use `is_some` or `is_none`",
                span,
            )),
            Some(Type::Unit) => Err(RuntimeError::new(
                "`()` cannot be used as a condition",
                span,
            )),
            _ => Ok(value.is_truthy()),
        }
    }
}
