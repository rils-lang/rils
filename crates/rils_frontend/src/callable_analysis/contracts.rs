use super::*;

impl Checker<'_> {
    pub(super) fn check_contracts(
        &mut self,
        call: &Expr,
        callee: &Expr,
        arguments: &[Expr],
        facts: &[Facts],
        receiver_facts: Option<Facts>,
    ) {
        self.check_signature_contracts(call, callee, arguments, facts);
        self.check_native_contracts(call, callee, facts);
        let definition = self
            .id(call)
            .and_then(|id| self.types.resolved_call(id))
            .and_then(|call| match call {
                ResolvedCall::Definition(id) => Some(*id),
                _ => None,
            })
            .or_else(|| self.definition(callee));
        let Some(function) = definition
            .and_then(|id| self.registry.names.get(&id))
            .and_then(|body| self.registry.functions.get(body))
            .cloned()
        else {
            return;
        };
        if !function.generics.iter().any(|p| {
            p.bounds.iter().any(|bound| {
                let required = self.declarations.resolve(bound, &function.module);
                self.bound_kind(&required).is_some()
            })
        }) {
            return;
        }
        let mut inputs = arguments
            .iter()
            .map(|argument| self.ty(argument))
            .collect::<Vec<_>>();
        let mut values = facts.to_vec();
        if let Expr::Member { object, .. } = callee {
            inputs.insert(0, self.ty(object));
            values.insert(0, receiver_facts.unwrap_or_default());
        }
        let mut bindings = HashMap::new();
        if let Expr::GenericPath {
            owner_arguments,
            arguments,
            ..
        } = callee
        {
            if let Some(owner_template) = &function.owner_type
                && !owner_arguments.is_empty()
                && let Some((_, owner_path)) = match callee {
                    Expr::GenericPath { segments, .. } => segments.split_last(),
                    _ => None,
                }
            {
                let actual_owner = self.declarations.resolve(
                    &Type::Named {
                        name: owner_path.join("::"),
                        arguments: owner_arguments.clone(),
                    },
                    &self.module,
                );
                let _ = crate::types::infer_generic_arguments(
                    &self.declarations.resolve(owner_template, &function.module),
                    &actual_owner,
                    &mut bindings,
                );
            } else {
                for (parameter, actual) in function.generics.iter().zip(owner_arguments.iter()) {
                    bindings.insert(
                        parameter.name.clone(),
                        self.declarations.resolve(actual, &self.module),
                    );
                }
            }
            for (parameter, actual) in function.generics.iter().rev().zip(arguments.iter().rev()) {
                bindings.insert(
                    parameter.name.clone(),
                    self.declarations.resolve(actual, &self.module),
                );
            }
        }
        let mut generic_facts = HashMap::new();
        for (index, (parameter, actual)) in function.parameters.iter().zip(&inputs).enumerate() {
            if let Some(expected) = self.parameter_template_type(parameter, &function) {
                let (mut infer_expected, mut infer_actual) = (&expected, actual);
                if index == 0 && matches!(callee, Expr::Member { .. }) {
                    while let Type::Reference { inner, .. } = infer_expected {
                        infer_expected = inner;
                    }
                    while let Type::Reference { inner, .. } = infer_actual {
                        infer_actual = inner;
                    }
                }
                let _ = crate::types::infer_generic_arguments(
                    infer_expected,
                    infer_actual,
                    &mut bindings,
                );
                if let Some(value_facts) = values.get(index) {
                    self.collect_generic_facts(
                        &expected,
                        value_facts,
                        &function.module,
                        &mut generic_facts,
                        0,
                    );
                }
            }
        }
        if let Some(expected) = function.return_type {
            let expected = match &function.owner_type {
                Some(owner) => crate::semantic::resolve_impl_self(expected, owner),
                None => expected.clone(),
            };
            let _ = crate::types::infer_generic_arguments(
                &self.declarations.resolve(&expected, &function.module),
                &self.ty(call),
                &mut bindings,
            );
        }
        let _ = crate::semantic::infer_callable_generics(
            &function.generics,
            &mut bindings,
            |bound, known| {
                self.declarations
                    .resolve(&bound.substitute(known), &function.module)
            },
        );
        self.check_callable_bound_list(
            &function.generics,
            &function.module,
            &bindings,
            &generic_facts,
            call.span(),
        );
    }

    pub(super) fn check_type_annotation_contracts(
        &mut self,
        annotation: &Type,
        value_ty: &Type,
        value_facts: &Facts,
        span: Span,
    ) {
        let Type::Named { name, .. } = annotation else {
            return;
        };
        let resolved = self.declarations.resolve(annotation, &self.module);
        let Type::Named {
            name: canonical, ..
        } = &resolved
        else {
            return;
        };
        let Some(decl) = self.registry.types.get(canonical).cloned() else {
            return;
        };
        if decl.fields.is_empty() {
            return;
        }
        let target_template = Type::Named {
            name: canonical.clone(),
            arguments: decl
                .generics
                .iter()
                .map(|p| Type::Variable(p.name.clone()))
                .collect(),
        };
        let mut target_facts = HashMap::new();
        self.collect_generic_facts(
            &target_template,
            value_facts,
            &decl.module,
            &mut target_facts,
            0,
        );
        self.check_alias_chain_contracts(name, value_ty, &decl, &target_facts, span);
    }

    pub(super) fn check_record_contracts(
        &mut self,
        path: &[String],
        field_values: &[(String, Type, Facts)],
        result_ty: &Type,
        span: Span,
    ) {
        let Type::Named {
            name: canonical,
            arguments: result_args,
        } = result_ty
        else {
            return;
        };
        let Some(decl) = self.registry.types.get(canonical).cloned() else {
            return;
        };
        let variant_name = self
            .declarations
            .variant(&path.join("::"), &self.module)
            .and_then(|variant| variant.canonical_path.rsplit_once("::"))
            .map(|(_, member)| member.to_owned())
            .or_else(|| {
                let (member, _) = path.split_last()?;
                decl.variants.contains_key(member).then(|| member.clone())
            });
        let declared_fields: Vec<(String, Type)> = match variant_name.as_deref() {
            Some(variant) => match decl.variants.get(variant) {
                Some(registry::VariantDecl::Record(fields)) => fields.clone(),
                _ => return,
            },
            None => decl.fields.clone(),
        };
        let mut bindings = decl
            .generics
            .iter()
            .zip(result_args)
            .map(|(p, arg)| (p.name.clone(), arg.clone()))
            .collect::<HashMap<_, _>>();
        let mut generic_facts = HashMap::new();
        for (name, actual_ty, value_facts) in field_values {
            if let Some((_, template)) = declared_fields.iter().find(|(field, _)| field == name) {
                let resolved = self.declarations.resolve(template, &decl.module);
                let _ = crate::types::infer_generic_arguments(&resolved, actual_ty, &mut bindings);
                self.collect_generic_facts(
                    &resolved,
                    value_facts,
                    &decl.module,
                    &mut generic_facts,
                    0,
                );
            }
        }
        let _ = crate::semantic::infer_callable_generics(
            &decl.generics,
            &mut bindings,
            |bound, known| {
                self.declarations
                    .resolve(&bound.substitute(known), &decl.module)
            },
        );
        self.check_callable_bound_list(
            &decl.generics,
            &decl.module,
            &bindings,
            &generic_facts,
            span,
        );
        let spelled_owner = if variant_name.is_some() {
            path.split_last()
                .map(|(_, owner)| owner.join("::"))
                .unwrap_or_default()
        } else {
            path.join("::")
        };
        if !spelled_owner.is_empty() {
            self.check_alias_chain_contracts(
                &spelled_owner,
                result_ty,
                &decl,
                &generic_facts,
                span,
            );
        }
    }

    pub(super) fn check_tuple_variant_contracts(
        &mut self,
        callee: &Expr,
        arg_types: &[Type],
        arg_facts: &[Facts],
        result_ty: &Type,
        span: Span,
    ) -> bool {
        let (path_str, spelled_owner) = match callee {
            Expr::Variable { name, .. } => (name.clone(), None),
            Expr::Path { segments, .. } | Expr::GenericPath { segments, .. } => (
                segments.join("::"),
                segments.split_last().map(|(_, owner)| owner.join("::")),
            ),
            _ => return false,
        };
        let is_variant = self.declarations.variant(&path_str, &self.module).is_some()
            || self
                .definition(callee)
                .and_then(|id| self.definitions.definition(id))
                .is_some_and(|def| def.kind == crate::semantic::SymbolKind::Variant);
        if !is_variant {
            return false;
        }
        let Type::Named {
            name: canonical,
            arguments: result_args,
        } = result_ty
        else {
            return true;
        };
        let Some(decl) = self.registry.types.get(canonical).cloned() else {
            return true;
        };
        let variant_name = self
            .declarations
            .variant(&path_str, &self.module)
            .and_then(|variant| variant.canonical_path.rsplit_once("::"))
            .map(|(_, member)| member.to_owned())
            .or_else(|| path_str.rsplit("::").next().map(str::to_owned));
        let Some(registry::VariantDecl::Tuple(fields)) = variant_name
            .as_deref()
            .and_then(|name| decl.variants.get(name))
            .cloned()
        else {
            return true;
        };
        let mut bindings = decl
            .generics
            .iter()
            .zip(result_args)
            .map(|(p, arg)| (p.name.clone(), arg.clone()))
            .collect::<HashMap<_, _>>();
        let mut generic_facts = HashMap::new();
        for ((template, actual_ty), value_facts) in fields.iter().zip(arg_types).zip(arg_facts) {
            let resolved = self.declarations.resolve(template, &decl.module);
            let _ = crate::types::infer_generic_arguments(&resolved, actual_ty, &mut bindings);
            self.collect_generic_facts(&resolved, value_facts, &decl.module, &mut generic_facts, 0);
        }
        let _ = crate::semantic::infer_callable_generics(
            &decl.generics,
            &mut bindings,
            |bound, known| {
                self.declarations
                    .resolve(&bound.substitute(known), &decl.module)
            },
        );
        self.check_callable_bound_list(
            &decl.generics,
            &decl.module,
            &bindings,
            &generic_facts,
            span,
        );
        if let Some(spelled_owner) = spelled_owner {
            self.check_alias_chain_contracts(
                &spelled_owner,
                result_ty,
                &decl,
                &generic_facts,
                span,
            );
        }
        true
    }

    fn check_alias_chain_contracts(
        &mut self,
        spelled_owner: &str,
        result_ty: &Type,
        target_decl: &registry::TypeDecl,
        target_facts: &HashMap<String, Facts>,
        span: Span,
    ) {
        let Some(mut current) = self
            .declarations
            .resolve_type_path(spelled_owner, &self.module)
        else {
            return;
        };
        let mut visited = std::collections::HashSet::new();
        while visited.insert(current.clone()) {
            let Some((alias_target, alias_module)) = self.declarations.declared_alias(&current)
            else {
                break;
            };
            let alias_target = alias_target.clone();
            let alias_module = alias_module.to_vec();
            let Some((alias_params, param_module)) =
                self.declarations.declared_type_parameters(&current)
            else {
                break;
            };
            let alias_params = alias_params.to_vec();
            let param_module = param_module.to_vec();
            let resolved_target = self.declarations.resolve(&alias_target, &alias_module);
            let mut bindings = HashMap::new();
            let _ =
                crate::types::infer_generic_arguments(&resolved_target, result_ty, &mut bindings);
            let _ = crate::semantic::infer_callable_generics(
                &alias_params,
                &mut bindings,
                |bound, known| {
                    self.declarations
                        .resolve(&bound.substitute(known), &param_module)
                },
            );
            let mut alias_facts = HashMap::new();
            if let Type::Named { arguments, .. } = &resolved_target {
                for (decl_param, arg) in target_decl.generics.iter().zip(arguments) {
                    if let Some(facts) = target_facts.get(&decl_param.name) {
                        self.collect_generic_facts(arg, facts, &alias_module, &mut alias_facts, 0);
                    }
                }
            }
            self.check_callable_bound_list(
                &alias_params,
                &param_module,
                &bindings,
                &alias_facts,
                span,
            );
            match &alias_target {
                Type::Named { name, .. } => {
                    let Some(next) = self.declarations.resolve_type_path(name, &alias_module)
                    else {
                        break;
                    };
                    current = next;
                }
                _ => break,
            }
        }
    }

    fn collect_generic_facts(
        &self,
        template: &Type,
        value_facts: &Facts,
        module: &[String],
        out: &mut HashMap<String, Facts>,
        depth: usize,
    ) {
        if depth >= 8 {
            return;
        }
        match template {
            Type::Reference { inner, .. } => {
                self.collect_generic_facts(inner, value_facts, module, out, depth + 1);
            }
            Type::Variable(name) | Type::BoundVariable { name, .. } => {
                out.entry(name.clone())
                    .and_modify(|existing| *existing = existing.meet(value_facts))
                    .or_insert_with(|| value_facts.clone());
            }
            Type::Tuple(elements) => {
                for (i, element) in elements.iter().enumerate() {
                    let child = value_facts
                        .fields
                        .get(&i.to_string())
                        .cloned()
                        .unwrap_or_default();
                    self.collect_generic_facts(element, &child, module, out, depth + 1);
                }
            }
            Type::Named { name, arguments } => {
                let canonical = self
                    .declarations
                    .resolve_type_path(name, module)
                    .unwrap_or_else(|| name.clone());
                let Some(decl) = self.registry.types.get(&canonical) else {
                    return;
                };
                if decl.fields.is_empty() {
                    return;
                }
                let mut subst = decl
                    .generics
                    .iter()
                    .zip(arguments)
                    .map(|(p, arg)| (p.name.clone(), arg.clone()))
                    .collect::<HashMap<_, _>>();
                let _ = crate::semantic::infer_callable_generics(
                    &decl.generics,
                    &mut subst,
                    |bound, known| {
                        self.declarations
                            .resolve(&bound.substitute(known), &decl.module)
                    },
                );
                for (field_name, field_template) in &decl.fields {
                    let instantiated = self
                        .declarations
                        .resolve(field_template, &decl.module)
                        .substitute(&subst);
                    let child = value_facts
                        .fields
                        .get(field_name)
                        .cloned()
                        .unwrap_or_default();
                    self.collect_generic_facts(&instantiated, &child, module, out, depth + 1);
                }
            }
            _ => {}
        }
    }

    fn check_callable_bound_list(
        &mut self,
        generics: &[GenericParameter],
        decl_module: &[String],
        bindings: &HashMap<String, Type>,
        generic_facts: &HashMap<String, Facts>,
        span: Span,
    ) {
        for generic in generics {
            for bound in &generic.bounds {
                let required = self
                    .declarations
                    .resolve(bound, decl_module)
                    .substitute(bindings);
                let Some(kind) = self.bound_kind(&required) else {
                    continue;
                };
                let Some(facts) = generic_facts.get(&generic.name) else {
                    continue;
                };
                let actual = bindings
                    .get(&generic.name)
                    .cloned()
                    .unwrap_or(Type::Unknown);
                let actual_signature = self.callable_signature(&actual);
                let expected_signature = callable_signature(&required);
                let capability = facts.kind.unwrap_or(CallableKind::Once);
                if actual_signature.is_none()
                    || actual_signature != expected_signature
                    || !capability.satisfies(kind)
                {
                    self.diagnostic(
                        format!(
                            "type `{actual}` does not implement required trait `{required}`: incompatible callable signature or capture capability"
                        ),
                        span,
                    );
                }
            }
        }
    }

    fn check_native_contracts(&mut self, call: &Expr, callee: &Expr, facts: &[Facts]) {
        let contract = match self.id(call).and_then(|id| self.types.resolved_call(id)) {
            Some(ResolvedCall::Native { symbol, .. }) => rils_builtins::native_signature(symbol)
                .map(|(signature, receiver)| (*symbol, signature, receiver)),
            Some(ResolvedCall::Import { name, .. }) => rils_builtins::builtin_function(name)
                .and_then(|declaration| {
                    declaration
                        .signature
                        .map(|signature| (declaration.path, signature, 0))
                }),
            _ => None,
        };
        let Some((symbol, signature, receiver)) = contract else {
            return;
        };
        // Member calls keep the receiver outside the explicit arguments; UFCS
        // calls pass it as the first argument.
        let offset = if matches!(callee, Expr::Member { .. }) {
            0
        } else {
            receiver
        };
        for &(index, required) in signature.parameter_capabilities {
            let Some(actual) = facts.get(index + offset) else {
                continue;
            };
            if !actual
                .kind
                .unwrap_or(CallableKind::Once)
                .satisfies(required)
            {
                self.diagnostic(format!("native callback argument {} of `{symbol}` has incompatible capture capability: requires {}", index + 1, required.trait_name()), call.span());
            }
        }
    }

    // Native declarations and source-default methods carry their generic
    // contracts in the resolved signature, without a source function DefId.
    fn check_signature_contracts(
        &mut self,
        call: &Expr,
        callee: &Expr,
        arguments: &[Expr],
        facts: &[Facts],
    ) {
        let Type::Function {
            parameters: Some(parameters),
            ..
        } = self.ty(callee)
        else {
            return;
        };
        if parameters.len() != arguments.len() {
            return;
        }
        let mut bindings = HashMap::new();
        for (expected, actual) in parameters.iter().zip(arguments) {
            let _ =
                crate::types::infer_generic_arguments(expected, &self.ty(actual), &mut bindings);
            if let Type::BoundVariable { bounds, .. } = expected {
                for bound in bounds {
                    if let Some(signature) = crate::semantic::callable_contract_signature(
                        &self.declarations.resolve(bound, &self.module),
                    ) {
                        let _ = crate::types::infer_generic_arguments(
                            &signature,
                            &self.ty(actual),
                            &mut bindings,
                        );
                    }
                }
            }
        }
        for ((expected, actual), facts) in parameters.iter().zip(arguments).zip(facts) {
            let Type::BoundVariable { bounds, .. } = expected else {
                continue;
            };
            for bound in bounds {
                let required = self.declarations.resolve_canonical(
                    &self
                        .declarations
                        .resolve(bound, &self.module)
                        .substitute(&bindings),
                );
                let Some(kind) = self.bound_kind(&required) else {
                    continue;
                };
                let actual = self.ty(actual);
                let signature = self.callable_signature(&actual);
                if signature.is_none()
                    || signature != callable_signature(&required)
                    || !facts.kind.unwrap_or(CallableKind::Once).satisfies(kind)
                {
                    self.diagnostic(format!("type `{actual}` does not implement required trait `{required}`: incompatible callable signature or capture capability"), call.span());
                }
            }
        }
    }
    fn callable_signature(&self, ty: &Type) -> Option<Type> {
        match ty {
            Type::Function {
                parameters: Some(_),
                ..
            } => Some(ty.clone()),
            Type::BoundVariable { bounds, .. } => bounds.iter().find_map(|bound| {
                self.bound_kind(bound)
                    .and_then(|_| callable_signature(bound))
            }),
            Type::Variable(name) => self
                .current
                .and_then(|body| self.registry.functions.get(&body))
                .and_then(|function| {
                    function
                        .generics
                        .iter()
                        .find(|parameter| parameter.name == *name)
                })
                .and_then(|parameter| {
                    parameter.bounds.iter().find_map(|bound| {
                        self.bound_kind(bound)
                            .and_then(|_| callable_signature(bound))
                    })
                }),
            _ => None,
        }
    }
}

fn callable_signature(bound: &Type) -> Option<Type> {
    let Type::Named { arguments, .. } = bound else {
        return None;
    };
    let [parameters, output] = arguments.as_slice() else {
        return None;
    };
    let parameters = match parameters {
        Type::Unit => Vec::new(),
        Type::Tuple(parameters) => parameters.clone(),
        _ => return None,
    };
    Some(Type::function(parameters, output.clone()))
}
