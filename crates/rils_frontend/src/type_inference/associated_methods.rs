//! Discharge an omitted associated owner's impl bounds at the path that introduced them.
use super::*;

pub(super) struct PendingInherentBounds {
    span: Span,
    member: String,
    signature: Type,
    requirements: Vec<(Type, Type)>,
    assumptions: HashMap<String, Type>,
    pub(super) call: Option<(ExprId, Vec<(ExprId, Type)>)>,
}

impl Inferencer<'_> {
    pub(super) fn declared_associated_function_type(
        &mut self,
        id: ExprId,
        span: Span,
        segments: &[String],
        owner_arguments: &[Type],
        method_arguments: &[Type],
    ) -> Option<Type> {
        let member = segments.last()?;
        let mut owner =
            self.with_parameter_bounds(&self.associated_owner(segments, owner_arguments)?);
        if let Type::Named { name, arguments } = &mut owner
            && arguments.is_empty()
        {
            if let Some(parameters) = self.declaration_types.type_parameter_names(name) {
                arguments.extend(
                    parameters
                        .into_iter()
                        .map(|p| Type::Variable(format!("#owner:{name}:{p}"))),
                );
            } else if let Some(definition) = self.types.get(name) {
                arguments.extend(
                    definition
                        .generic_parameters
                        .iter()
                        .map(|p| Type::Variable(format!("#owner:{name}:{p}"))),
                );
            } else if let Some(builtin) = crate::standard_library::builtin_named_declaration(name) {
                arguments.extend(
                    builtin
                        .type_parameters
                        .iter()
                        .map(|p| Type::Variable(format!("#owner:{name}:{p}"))),
                );
            }
        }
        let trait_owner = matches!(&owner, Type::Named { name, .. } if self.declaration_types.trait_parameters(name).is_some());
        if !trait_owner
            && method_arguments.is_empty()
            && let Some(signature) = self.selected_member_type(&owner, member, false)
        {
            return Some(signature);
        }
        if !trait_owner
            && method_arguments.is_empty()
            && let Some(signature) = self.builtin_impl_function_type(&owner, None, member, false)
        {
            return Some(signature);
        }
        if !trait_owner
            && method_arguments.is_empty()
            && let Some((implementation, method)) = self
                .declaration_types
                .builtin_inherent_template(&owner, member)
        {
            let target = self
                .declaration_types
                .resolve(&implementation.target, &implementation.module);
            let parameters = method
                .parameters
                .iter()
                .map(|parameter| {
                    let ty = parameter
                        .type_annotation
                        .as_ref()
                        .map(|ty| {
                            crate::semantic::resolve_impl_self(
                                &self.declaration_types.resolve(ty, &implementation.module),
                                &target,
                            )
                        })
                        .unwrap_or_else(|| target.clone());
                    self.syntax_type(&ty)
                })
                .collect();
            let return_type = method
                .return_type
                .as_ref()
                .map(|ty| {
                    crate::semantic::resolve_impl_self(
                        &self.declaration_types.resolve(ty, &implementation.module),
                        &target,
                    )
                })
                .unwrap_or(Type::Unit);
            return Some(Type::function(parameters, self.syntax_type(&return_type)));
        }
        let instance = match self
            .declaration_types
            .source_method_instance(&owner, member)
        {
            Some(instance) => instance,
            None if owner_arguments.is_empty() && segments[..segments.len() - 1] != ["Self"] => {
                self.declaration_types
                    .inherent_method_template(&owner, member)?
            }
            None => return None,
        };
        let Type::Named { name, .. } = owner else {
            return None;
        };
        if !self.declaration_types.is_declared_type(&name) {
            return None;
        }
        let definition = self.types.get(&name);
        let mut method_bindings = instance.bindings.clone();
        for (parameter, actual) in instance
            .method_parameters
            .iter()
            .zip(method_arguments.iter())
        {
            method_bindings.insert(parameter.name.clone(), self.syntax_type(actual));
        }
        let method = definition
            .and_then(|definition| definition.methods.get(&instance.source_method))
            .or(instance.signature.as_ref())?
            .substitute(&method_bindings);
        let receiver = definition
            .and_then(|definition| definition.method_receivers.get(&instance.source_method))
            .or(instance.receiver.as_ref());
        let signature = if let Some(receiver) = receiver
            && let Type::Function {
                parameters: Some(parameters),
                return_type,
            } = method
        {
            let mut parameters = parameters;
            parameters.insert(0, receiver.substitute(&method_bindings));
            Type::function(parameters, *return_type)
        } else {
            method
        };
        if !instance.missing_bounds.is_empty() {
            self.defer_inherent_bounds(id, span, member, &signature, instance.missing_bounds);
        }
        Some(signature)
    }

    pub(super) fn with_parameter_bounds(&self, ty: &Type) -> Type {
        calls::map_type(ty, &mut |ty| {
            let name = match ty {
                Type::BoundVariable { .. } => return Some(ty.clone()),
                Type::Variable(name) => name,
                Type::Named { name, arguments } if arguments.is_empty() => name,
                _ => return None,
            };
            let binding = &self.lookup(name)?.ty;
            matches!(binding, Type::BoundVariable { name: parameter, .. } if parameter == name)
                .then(|| self.syntax_type(binding))
        })
    }

    fn defer_inherent_bounds(
        &mut self,
        id: ExprId,
        span: Span,
        member: &str,
        signature: &Type,
        requirements: Vec<(Type, Type)>,
    ) {
        let assumptions = self
            .scopes
            .iter()
            .flat_map(|scope| scope.iter())
            .filter(|(name, b)| matches!(&b.ty, Type::BoundVariable { name: p, .. } if p == *name))
            .map(|(name, b)| (name.clone(), self.syntax_type(&b.ty)))
            .collect();
        self.pending_inherent_bounds.insert(
            id,
            PendingInherentBounds {
                span: crate::analysis::member_name_span(span, member),
                member: member.into(),
                signature: signature.clone(),
                requirements,
                assumptions,
                call: None,
            },
        );
    }

    pub(super) fn check_pending_inherent_bounds(&mut self) {
        for (id, mut pending) in std::mem::take(&mut self.pending_inherent_bounds) {
            let types = &self.result.expression_types_by_id;
            let signature = match pending.call.take() {
                Some((result, args)) => Type::function(
                    args.into_iter()
                        .map(|(id, original)| {
                            if known_owner_arguments(&original).is_type_witness() {
                                original
                            } else {
                                types[&id].clone()
                            }
                        })
                        .collect(),
                    known_owner_arguments(&types[&result]),
                ),
                None => types[&id].clone(),
            };
            if let Err(message) = pending.check_signature(&signature, &self.declaration_types) {
                let span = pending.span;
                let error = crate::analysis::AnalysisDiagnostic::error(message, span);
                self.unresolved.insert(id, (span, error));
            }
        }
    }
}

impl PendingInherentBounds {
    fn check_signature(
        &self,
        actual: &Type,
        declarations: &crate::semantic::DeclarationTypeResolver,
    ) -> Result<(), String> {
        let bindings = crate::semantic::associated_signature_bindings(&self.signature, actual)
            .ok_or_else(|| {
                format!(
                    "cannot infer consistent owner type arguments for method `{}`",
                    self.member
                )
            })?;
        let instantiate = |ty: &Type| {
            known_owner_arguments(&ty.substitute(&bindings).substitute(&self.assumptions))
        };
        for (actual, required) in &self.requirements {
            let actual = instantiate(actual);
            let required = instantiate(required);
            if !actual.is_type_witness() || !required.is_type_witness() {
                return Err(format!(
                    "cannot infer the owner type arguments for method `{}`",
                    self.member
                ));
            }
            if declarations.trait_obligation(&actual, &required)
                != crate::semantic::TraitObligation::Satisfied
            {
                return Err(format!(
                    "type `{actual}` does not implement required trait `{required}` for method `{}`",
                    self.member
                ));
            }
        }
        Ok(())
    }
}

fn known_owner_arguments(ty: &Type) -> Type {
    calls::map_type(ty, &mut |ty| {
        matches!(ty, Type::Variable(name) if name.starts_with('#')).then_some(Type::Unknown)
    })
}
