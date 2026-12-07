//! Instantiate declaration-owned implementation bodies for dynamic trait calls.

use super::*;

impl<'a> FunctionLowerer<'a> {
    pub(super) fn builtin_impl_value(
        &mut self,
        expression: &'a Expr,
    ) -> Result<Option<HirExpression>, CompileError> {
        let Some(Type::Function {
            parameters: Some(parameters),
            return_type,
        }) = self.expression_type(expression)
        else {
            return Ok(None);
        };
        let (target, required, member, object) = match expression {
            Expr::Member { object, name, .. } => {
                let Some(target) = self.expression_type(object) else {
                    return Ok(None);
                };
                if self.declaration_types.has_field(&target, name) {
                    return Ok(None);
                }
                (target, None, name.as_str(), Some(object.as_ref()))
            }
            Expr::QualifiedPath {
                target,
                trait_name,
                trait_arguments,
                member,
                ..
            } => (
                self.signature_type(target),
                Some(self.signature_type(&Type::Named {
                    name: trait_name.clone(),
                    arguments: trait_arguments.clone(),
                })),
                member.as_str(),
                None,
            ),
            Expr::Path { segments, .. } | Expr::GenericPath { segments, .. } => {
                let Some((member, owner)) = segments.split_last() else {
                    return Ok(None);
                };
                let owner = self.signature_type(&Type::Named {
                    name: owner.join("::"),
                    arguments: match expression {
                        Expr::GenericPath {
                            owner_arguments, ..
                        } => owner_arguments.clone(),
                        _ => Vec::new(),
                    },
                });
                if let Type::Named { name, .. } = &owner
                    && !self.declaration_types.is_declared_type(name)
                    && rils_frontend::standard_library::builtin_trait_name(name).is_some()
                {
                    let Some(target) = parameters.first() else {
                        return Ok(None);
                    };
                    (target.clone(), Some(owner), member.as_str(), None)
                } else {
                    (owner, None, member.as_str(), None)
                }
            }
            _ => return Ok(None),
        };
        let Some((implementation, receiver)) =
            self.declaration_types
                .builtin_impl_method(&target, required.as_ref(), member)
        else {
            return Ok(None);
        };
        let name = rils_frontend::builtin_impl_function_name(implementation, member);
        let Some(function) = self.symbol_id(self.functions, &name) else {
            return Err(CompileError::new(
                format!("exported implementation `{name}` has no compiled body"),
                expression.span(),
            ));
        };
        let mut actual = parameters;
        let receiver = match receiver {
            rils_builtins::ReceiverMode::Owned => ReceiverMode::Owned,
            rils_builtins::ReceiverMode::Shared => ReceiverMode::Reference { mutable: false },
            rils_builtins::ReceiverMode::Mutable => ReceiverMode::Reference { mutable: true },
        };
        if object.is_some() {
            actual.insert(
                0,
                match receiver {
                    ReceiverMode::Owned => target,
                    ReceiverMode::Reference { mutable } => Type::Reference {
                        mutable,
                        inner: Box::new(target),
                    },
                },
            );
        }
        let function = self.instantiate_function(
            function,
            &actual,
            Some(&return_type),
            &[],
            expression.span(),
        )?;
        Ok(Some(if let Some(object) = object {
            HirExpression::BindMethod {
                function,
                receiver: Box::new(self.method_receiver(object, receiver)?),
                span: expression.span(),
            }
        } else {
            HirExpression::Function {
                function,
                span: expression.span(),
            }
        }))
    }

    pub(super) fn instantiate_builtin_impls(
        &self,
        target: &Type,
        iterators: &mut HashMap<String, HirIteratorMethods>,
        implementations: &mut Vec<HirTraitImplementation>,
    ) -> Result<(), CompileError> {
        for declaration in rils_frontend::builtin_impls() {
            let mut bindings = HashMap::new();
            if crate::types::infer_generic_arguments(&declaration.target, target, &mut bindings)
                .is_err()
            {
                continue;
            }
            let required = self
                .declaration_types
                .resolve(&declaration.trait_type, &declaration.module)
                .substitute(&bindings);
            if implementations.iter().any(|entry| {
                entry.target == target.to_string() && entry.trait_name == required.to_string()
            }) {
                continue;
            }
            let mut methods = HashMap::new();
            let mut source = SourceId::UNKNOWN;
            for method in &declaration.methods {
                if !method.generic_parameters.is_empty()
                    || !self
                        .declaration_types
                        .builtin_impl_method(target, Some(&required), &method.name)
                        .is_some_and(|(id, _)| id == declaration.id)
                {
                    continue;
                }
                let Some(specialized) =
                    rils_frontend::specialize_builtin_impl(declaration.id, target, &method.name)
                else {
                    continue;
                };
                let name = rils_frontend::builtin_impl_function_name(declaration.id, &method.name);
                let function = self.symbol_id(self.functions, &name).ok_or_else(|| {
                    CompileError::new(
                        format!("exported implementation `{name}` has no compiled body"),
                        method.span,
                    )
                })?;
                let arguments = specialized
                    .parameters
                    .iter()
                    .map(|parameter| {
                        parameter
                            .type_annotation
                            .clone()
                            .unwrap_or_else(|| target.clone())
                    })
                    .collect::<Vec<_>>();
                let span = self
                    .generated
                    .templates
                    .get(&function)
                    .map_or(method.span, |template| template.name_span);
                let function = self.instantiate_function(
                    function,
                    &arguments,
                    specialized.return_type.as_ref(),
                    &[],
                    span,
                )?;
                source = span.source;
                methods.insert(method.name.clone(), function);
                let trait_name = match &required {
                    Type::Named { name, .. } => {
                        rils_frontend::standard_library::builtin_trait_name(name)
                    }
                    _ => None,
                };
                match (trait_name, method.name.as_str()) {
                    (Some("Iterator"), "next") => {
                        iterators.entry(target.to_string()).or_default().next = Some(function)
                    }
                    (Some("IntoIterator"), "into_iter") => {
                        iterators.entry(target.to_string()).or_default().into_iter = Some(function)
                    }
                    _ => {}
                }
            }
            if !methods.is_empty() {
                implementations.push(HirTraitImplementation {
                    source,
                    target: target.to_string(),
                    trait_name: required.to_string(),
                    methods,
                    generic_methods: Vec::new(),
                });
            }
        }
        Ok(())
    }
}
