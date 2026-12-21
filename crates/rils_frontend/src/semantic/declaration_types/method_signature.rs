//! Instantiate editor call signatures in the method's declaring scope.
use super::*;
use crate::{
    Span,
    analysis::{MethodHover, NativeMethod, SelectedMethod, impl_method_detail},
    ast::ImplMethod,
    types::FunctionSignature,
};
use rils_builtins::ReceiverMode;

#[derive(Clone, Debug)]
pub(super) struct InherentMethod {
    pub receiver: Option<ReceiverMode>,
    pub(super) receiver_type: Option<Type>,
    pub(super) definition: Span,
    pub(super) visibility: crate::ast::Visibility,
    pub(super) scope: crate::exports::ExportVisibility,
    pub(super) signature: Type,
    pub(super) inferred_return: Option<Type>,
    pub(super) inferred_parameters: Vec<Option<Type>>,
    pub(super) generic_parameters: Vec<crate::ast::GenericParameter>,
    generics: Vec<String>,
    pub(super) detail: String,
}

impl InherentMethod {
    pub(super) fn new(method: &ImplMethod, scope: crate::exports::ExportVisibility) -> Self {
        let non_self_count = method
            .parameters
            .iter()
            .filter(|p| p.name != "self")
            .count();
        Self {
            receiver: receivers::source_receiver(&method.parameters),
            receiver_type: method
                .parameters
                .first()
                .filter(|p| p.name == "self")
                .and_then(|p| p.type_annotation.clone()),
            definition: method.name_span,
            visibility: method.visibility.clone(),
            scope,
            signature: signature_template(
                &method.parameters,
                method.return_type.clone().unwrap_or(Type::Unknown),
            ),
            inferred_return: None,
            inferred_parameters: vec![None; non_self_count],
            generic_parameters: method.generic_parameters.clone(),
            generics: method
                .generic_parameters
                .iter()
                .map(|p| p.name.clone())
                .collect(),
            detail: impl_method_detail(method),
        }
    }
}

impl DeclarationTypeResolver {
    pub(crate) fn inherent_method_signature_by_definition(&self, definition: Span) -> Option<Type> {
        for decl in &self.inherent_methods {
            for method in decl.methods.values() {
                if method.definition == definition {
                    return Some(decl.resolved_method_types(self, method).0);
                }
            }
        }
        None
    }

    pub(crate) fn update_inferred_inherent_method_signature(
        &mut self,
        definition: Span,
        signature: &Type,
    ) -> bool {
        let Type::Function {
            parameters: Some(inferred_params),
            return_type: inferred_return,
        } = signature
        else {
            return false;
        };
        let mut changed = false;
        for decl in &mut self.inherent_methods {
            for method in decl.methods.values_mut() {
                if method.definition != definition {
                    continue;
                }
                let Type::Function {
                    parameters: Some(method_params),
                    return_type: method_return,
                } = &method.signature
                else {
                    continue;
                };
                if **method_return == Type::Unknown
                    && **inferred_return != Type::Unknown
                    && method.inferred_return.as_ref() != Some(inferred_return.as_ref())
                {
                    method.inferred_return = Some((**inferred_return).clone());
                    changed = true;
                }
                let offset = usize::from(method.receiver.is_some());
                if let Some(non_self_params) = inferred_params.get(offset..)
                    && non_self_params.len() == method_params.len()
                {
                    if method.inferred_parameters.len() < method_params.len() {
                        method.inferred_parameters.resize(method_params.len(), None);
                    }
                    for ((declared, slot), inferred) in method_params
                        .iter()
                        .zip(method.inferred_parameters.iter_mut())
                        .zip(non_self_params)
                    {
                        if *declared == Type::Unknown
                            && *inferred != Type::Unknown
                            && slot.as_ref() != Some(inferred)
                        {
                            *slot = Some(inferred.clone());
                            changed = true;
                        }
                    }
                }
            }
        }
        changed
    }

    pub(crate) fn source_inherent_completions(&self, target: &Type) -> Vec<(String, String)> {
        let mut methods = std::collections::BTreeMap::new();
        if let Some(index) = self.impl_index() {
            index.for_each_inherent_for_target(self, target, |idx| {
                let decl = &self.inherent_methods[idx];
                if decl.matches_target_with_resolved(self, &index.inherent_targets[idx], target) {
                    for (name, method) in &decl.methods {
                        if method.receiver.is_some() {
                            methods
                                .entry(name)
                                .and_modify(|entry| *entry = None)
                                .or_insert(Some(&method.detail));
                        }
                    }
                }
                true
            });
        } else {
            for decl in &self.inherent_methods {
                let resolved_target = self.resolve(&decl.target, &decl.module);
                if decl.matches_target_with_resolved(self, &resolved_target, target) {
                    for (name, method) in &decl.methods {
                        if method.receiver.is_some() {
                            methods
                                .entry(name)
                                .and_modify(|entry| *entry = None)
                                .or_insert(Some(&method.detail));
                        }
                    }
                }
            }
        }
        let mut result: Vec<_> = methods
            .into_iter()
            .filter_map(|(name, detail)| Some((name.clone(), detail?.clone())))
            .collect();
        if !matches!(target, Type::Named { name, .. } if self.is_declared_type(name)) {
            for (name, detail) in self.builtin_inherent_completions(target) {
                if !result.iter().any(|(existing, _)| existing == &name) {
                    result.push((name, detail));
                }
            }
        }
        result
    }

    pub(super) fn source_inherent_path_completions(
        &self,
        owner: &Type,
        module: &[String],
        source: crate::SourceId,
    ) -> Vec<(String, crate::analysis::SymbolKind, String, Option<Span>)> {
        let Type::Named {
            name: canonical_owner,
            arguments,
        } = owner
        else {
            return Vec::new();
        };
        let mut probe = owner.clone();
        if arguments.is_empty()
            && let Some(declaration) = self.type_parameters.get(canonical_owner.as_str())
            && let Type::Named {
                arguments: probe_arguments,
                ..
            } = &mut probe
        {
            probe_arguments.extend(
                declaration
                    .parameters
                    .iter()
                    .map(|p| Type::Variable(format!("#owner:{canonical_owner}:{}", p.name))),
            );
        }
        let mut methods = std::collections::BTreeMap::new();
        let mut visit_decl = |decl: &receivers::InherentImplementation, resolved_target: &Type| {
            let matches_owner = if arguments.is_empty() {
                matches!(
                    resolved_target,
                    Type::Named { name, .. } if name == canonical_owner
                )
            } else {
                false
            };
            let matches_probe =
                matches_owner || decl.matches_target_with_resolved(self, resolved_target, &probe);
            if !matches_probe {
                return;
            }
            for (name, method) in &decl.methods {
                if self.is_inherent_method_visible(method, module, source) {
                    let kind = if method.receiver.is_some() {
                        crate::analysis::SymbolKind::Method
                    } else {
                        crate::analysis::SymbolKind::Function
                    };
                    methods
                        .entry(name.clone())
                        .or_insert_with(|| (kind, method.detail.clone(), Some(method.definition)));
                }
            }
        };
        if let Some(index) = self.impl_index() {
            index.for_each_inherent_for_target(self, owner, |idx| {
                visit_decl(&self.inherent_methods[idx], &index.inherent_targets[idx]);
                true
            });
        } else {
            for decl in &self.inherent_methods {
                let resolved_target = self.resolve(&decl.target, &decl.module);
                visit_decl(decl, &resolved_target);
            }
        }
        methods
            .into_iter()
            .map(|(name, (kind, detail, span))| (name, kind, detail, span))
            .collect()
    }
    /// Resolve a stored source signature by its declaration, including the impl target.
    pub(crate) fn source_method_span(&self, target: &Type, name: &str) -> Option<Span> {
        self.source_method_instance(target, name)
            .map(|method| method.definition)
    }

    pub(crate) fn associated_inherent_method_info(
        &self,
        owner: &str,
        owner_arguments: &[Type],
        module: &[String],
        member: &str,
    ) -> Option<(Span, String, String)> {
        let mut resolved = self.associated_owner(
            &Type::Named {
                name: owner.to_owned(),
                arguments: owner_arguments.to_vec(),
            },
            module,
        );
        let Type::Named {
            name: canonical_owner,
            arguments,
        } = &mut resolved
        else {
            return None;
        };
        if self.traits.contains_key(canonical_owner.as_str()) {
            return None;
        }
        let canonical_owner = canonical_owner.clone();
        if arguments.is_empty()
            && let Some(declaration) = self.type_parameters.get(&canonical_owner)
        {
            arguments.extend(
                declaration
                    .parameters
                    .iter()
                    .map(|p| Type::Variable(format!("#owner:{canonical_owner}:{}", p.name))),
            );
        }
        let index = self.impl_index();
        let mut matched: Option<(Span, String)> = None;
        let mut ambiguous = false;
        if let Some(index) = &index {
            if let Some(indices) = index.inherent_by_method.get(member) {
                for &idx in indices {
                    if let Some((method, _)) = self.inherent_methods[idx]
                        .matching_method_with_resolved(
                            self,
                            &index.inherent_targets[idx],
                            &resolved,
                            member,
                        )
                    {
                        if matched.is_some() {
                            ambiguous = true;
                            break;
                        }
                        matched = Some((method.definition, method.detail.clone()));
                    }
                }
            }
        } else {
            for decl in &self.inherent_methods {
                if let Some((method, _)) = decl.matching_method(self, &resolved, member) {
                    if matched.is_some() {
                        ambiguous = true;
                        break;
                    }
                    matched = Some((method.definition, method.detail.clone()));
                }
            }
        }
        if let Some((span, detail)) = matched {
            return (!ambiguous).then_some((span, detail, canonical_owner));
        }
        let mut by_owner_match: Option<(Span, String)> = None;
        let mut by_owner_ambiguous = false;
        if let Some(index) = &index {
            if let Some(indices) = index.inherent_by_method.get(member) {
                for &idx in indices {
                    let Some(method) = self.inherent_methods[idx].methods.get(member) else {
                        continue;
                    };
                    let Type::Named { name, .. } = &index.inherent_targets[idx] else {
                        continue;
                    };
                    if name == &canonical_owner {
                        if by_owner_match.is_some() {
                            by_owner_ambiguous = true;
                            break;
                        }
                        by_owner_match = Some((method.definition, method.detail.clone()));
                    }
                }
            }
        } else {
            for decl in &self.inherent_methods {
                let Some(method) = decl.methods.get(member) else {
                    continue;
                };
                let Type::Named { name, .. } = self.resolve(&decl.target, &decl.module) else {
                    continue;
                };
                if name == canonical_owner {
                    if by_owner_match.is_some() {
                        by_owner_ambiguous = true;
                        break;
                    }
                    by_owner_match = Some((method.definition, method.detail.clone()));
                }
            }
        }
        let (span, detail) = by_owner_match?;
        (!by_owner_ambiguous).then_some((span, detail, canonical_owner))
    }

    pub(crate) fn source_method_instance(
        &self,
        target: &Type,
        name: &str,
    ) -> Option<receivers::SourceMethodInstance> {
        let mut selected = None;
        let mut ambiguous = false;
        if let Some(index) = self.impl_index() {
            if let Some(indices) = index.inherent_by_method.get(name) {
                for &idx in indices {
                    let decl = &self.inherent_methods[idx];
                    if let Some((method, bindings)) = decl.matching_method_with_resolved(
                        self,
                        &index.inherent_targets[idx],
                        target,
                        name,
                    ) {
                        if selected.is_some() {
                            ambiguous = true;
                            break;
                        }
                        selected = Some((decl, method, bindings));
                    }
                }
            }
        } else {
            for decl in &self.inherent_methods {
                if let Some((method, bindings)) = decl.matching_method(self, target, name) {
                    if selected.is_some() {
                        ambiguous = true;
                        break;
                    }
                    selected = Some((decl, method, bindings));
                }
            }
        }
        if let Some((decl, method, bindings)) = selected {
            if ambiguous {
                return None;
            }
            let (signature, receiver) = decl.resolved_method_types(self, method);
            return Some(receivers::SourceMethodInstance {
                definition: method.definition,
                source_method: SourceMethodId::new(decl.span, "", name),
                bindings,
                method_parameters: method.generic_parameters.clone(),
                method_module: decl.module.clone(),
                missing_bounds: Vec::new(),
                signature: Some(signature),
                receiver,
            });
        }
        let candidates = self.member_candidates(target, name)?;
        let mut eligible = candidates
            .iter()
            .filter(|(_, result)| *result == TraitObligation::Satisfied);
        let (required, _) = eligible.next()?;
        if eligible.next().is_some() {
            return None;
        }
        let declaration = self.source_trait_implementation(target, required)?;
        let (source_method, definition) = declaration.method_locations.get(name)?;
        Some(receivers::SourceMethodInstance {
            definition: *definition,
            source_method: source_method.clone(),
            bindings: self.implementation_bindings(declaration, target, Some(required))?,
            method_parameters: declaration
                .method_parameters
                .get(name)
                .cloned()
                .unwrap_or_default(),
            method_module: declaration.module.clone(),
            missing_bounds: Vec::new(),
            signature: None,
            receiver: None,
        })
    }

    pub(super) fn trait_call_signature(
        &self,
        method: &crate::ast::TraitMethod,
        required: &Type,
        self_type: &Type,
        dot: bool,
        arguments: &[Type],
        result: Option<&Type>,
    ) -> Option<(FunctionSignature, HashMap<String, Type>)> {
        let generics: Vec<_> = method
            .generic_parameters
            .iter()
            .map(|p| p.name.clone())
            .collect();
        let declared = signature_template(
            &method.parameters,
            method.return_type.clone().unwrap_or(Type::Unit),
        );
        let inferred = method_bindings(&declared, &generics, arguments, result);
        let resolved = self.instantiated_trait_member(required, self_type, &method.name, &inferred);
        let source_receiver_included = resolved.is_some()
            && matches!(required, Type::Named { name, .. } if self.traits.contains_key(name));
        let mut call = call_signature(
            resolved.unwrap_or_else(|| declared.substitute(&inferred)),
            result,
        )?;
        if let Some(mode) = self.trait_receiver_mode(required, &method.name)
            && let Some(parameters) = &mut call.parameters
        {
            if source_receiver_included && dot {
                parameters.remove(0);
            }
            if !source_receiver_included && !dot {
                parameters.insert(
                    0,
                    match mode {
                        ReceiverMode::Owned => self_type.clone(),
                        ReceiverMode::Shared | ReceiverMode::Mutable => Type::Reference {
                            mutable: mode == ReceiverMode::Mutable,
                            inner: Box::new(self_type.clone()),
                        },
                    },
                );
            }
        }
        Some((call, inferred))
    }

    pub(super) fn inherent_call(
        &self,
        target: &Type,
        member: &str,
        arguments: &[Type],
        result: Option<&Type>,
    ) -> Option<SelectedMethod> {
        let mut selected = None;
        let mut ambiguous = false;
        if let Some(index) = self.impl_index() {
            if let Some(indices) = index.inherent_by_method.get(member) {
                for &idx in indices {
                    let decl = &self.inherent_methods[idx];
                    if let Some((method, bindings)) = decl.matching_method_with_resolved(
                        self,
                        &index.inherent_targets[idx],
                        target,
                        member,
                    ) && method.receiver.is_some()
                    {
                        if selected.is_some() {
                            ambiguous = true;
                            break;
                        }
                        selected = Some((decl, method, bindings));
                    }
                }
            }
        } else {
            for decl in &self.inherent_methods {
                if let Some((method, bindings)) = decl.matching_method(self, target, member)
                    && method.receiver.is_some()
                {
                    if selected.is_some() {
                        ambiguous = true;
                        break;
                    }
                    selected = Some((decl, method, bindings));
                }
            }
        }
        let Some((decl, method, mut bindings)) = selected else {
            if matches!(target, Type::Named { name, .. } if self.is_declared_type(name)) {
                return None;
            }
            if let Some((implementation, method, mut bindings)) =
                self.builtin_inherent_impl_match(target, member)
                && crate::builtin_impls::receiver_mode(method).is_some()
            {
                bindings.insert("Self".into(), target.clone());
                let raw_sig = signature_template(
                    &method.parameters,
                    method.return_type.clone().unwrap_or(Type::Unit),
                );
                let signature = self.resolve(&raw_sig, &implementation.module);
                let generics: Vec<_> = method
                    .generic_parameters
                    .iter()
                    .map(|p| p.name.clone())
                    .collect();
                let inferred = method_bindings(&signature, &generics, arguments, result);
                bindings.extend(inferred);
                let signature = self.resolve_canonical(
                    &receivers::resolve_impl_self(&signature, target).substitute(&bindings),
                );
                let detail_line = impl_method_detail(method);
                let mut detail = super::method_hover::declared_impl_detail(
                    &implementation.generic_parameters,
                    &bindings,
                    None,
                    &implementation.target,
                    &detail_line,
                );
                append_method_bindings(&mut detail, &generics, &bindings);
                return Some(SelectedMethod {
                    self_type: Some(target.clone()),
                    trait_type: None,
                    hover: MethodHover {
                        owner: self.method_owner_path(target),
                        detail: self.display_text(&detail),
                        documentation: implementation.method_doc(member).trim(),
                    },
                    definition: None,
                    signature: call_signature(signature, result)?,
                });
            }
            let method = NativeMethod::inherent(target, member)?;
            let generics: Vec<_> = method
                .generics
                .iter()
                .map(|name| (*name).to_owned())
                .collect();
            let inferred = method_bindings(&method.ty, &generics, arguments, result);
            let signature = call_signature(method.ty.substitute(&inferred), result)?;
            let contract = crate::standard_library::builtin_member_for_type(target, member)
                .and_then(crate::standard_library::method_contract);
            let mut detail = if let Some(contract) = contract
                && let Some((_, _, bindings)) = crate::standard_library::builtin_owner(target)
            {
                let bindings = bindings
                    .into_iter()
                    .map(|(name, ty)| (name.to_owned(), ty))
                    .collect();
                super::method_hover::declared_impl_detail(
                    &contract.owner_parameters,
                    &bindings,
                    None,
                    &contract.target,
                    &contract.signature,
                )
            } else {
                method.detail()
            };
            append_method_bindings(&mut detail, &generics, &inferred);
            return Some(SelectedMethod {
                self_type: Some(target.clone()),
                trait_type: None,
                hover: MethodHover {
                    owner: self.method_owner_path(target),
                    detail: self.display_text(&detail),
                    documentation: method.documentation.trim(),
                },
                definition: None,
                signature,
            });
        };
        if ambiguous {
            return None;
        }
        bindings.insert("Self".into(), target.clone());
        let mut signature = self.resolve(&method.signature, &decl.module);
        if let Type::Function {
            parameters: Some(parameters),
            return_type,
        } = &mut signature
        {
            if **return_type == Type::Unknown
                && let Some(inferred) = &method.inferred_return
            {
                **return_type = self.resolve_canonical(inferred);
            }
            for (slot, inferred) in parameters.iter_mut().zip(&method.inferred_parameters) {
                if *slot == Type::Unknown
                    && let Some(inferred) = inferred
                {
                    *slot = self.resolve_canonical(inferred);
                }
            }
        }
        let inferred = method_bindings(&signature, &method.generics, arguments, result);
        bindings.extend(inferred);
        let signature = self.resolve_canonical(&signature.substitute(&bindings));
        let mut detail = super::method_hover::declared_impl_detail(
            &decl.parameters,
            &bindings,
            None,
            &decl.target,
            &method.detail,
        );
        append_method_bindings(&mut detail, &method.generics, &bindings);
        Some(SelectedMethod {
            self_type: Some(target.clone()),
            trait_type: None,
            hover: MethodHover {
                owner: self.method_owner_path(target),
                detail: self.display_text(&detail),
                documentation: "",
            },
            definition: Some(method.definition),
            signature: call_signature(signature, result)?,
        })
    }
}

fn append_method_bindings(detail: &mut String, names: &[String], bindings: &HashMap<String, Type>) {
    let inferred: Vec<_> = names
        .iter()
        .filter_map(|name| bindings.get(name).map(|ty| format!("{name} = {ty}")))
        .collect();
    if !inferred.is_empty() {
        detail.push_str(&format!("\n\n{}", inferred.join(", ")));
    }
}

fn signature_template(parameters: &[crate::ast::Parameter], result: Type) -> Type {
    Type::function(
        parameters
            .iter()
            .filter(|p| p.name != "self")
            .map(|p| p.type_annotation.clone().unwrap_or(Type::Unknown))
            .collect(),
        result,
    )
}

/// Infer just the method's own variables. Caller variables and owner arguments
/// can have identical spellings and are not inference variables here.
fn method_bindings(
    signature: &Type,
    generics: &[String],
    arguments: &[Type],
    result: Option<&Type>,
) -> HashMap<String, Type> {
    let mut inferred = HashMap::new();
    if !generics.is_empty()
        && let Type::Function {
            parameters: Some(parameters),
            return_type,
        } = signature
    {
        let inputs = parameters.iter().zip(arguments);
        let output = result.map(|ty| (return_type.as_ref(), ty));
        for (expected, actual) in inputs.chain(output).filter(|(_, ty)| ty.is_type_witness()) {
            if crate::types::infer_generic_arguments(expected, actual, &mut inferred).is_err() {
                return HashMap::new();
            }
        }
        inferred.retain(|name, ty| generics.contains(name) && ty.is_type_witness());
    }
    inferred
}

fn call_signature(ty: Type, result: Option<&Type>) -> Option<FunctionSignature> {
    let Type::Function {
        parameters,
        return_type,
    } = ty
    else {
        return None;
    };
    let return_type = if !return_type.is_concrete_type() {
        result
            .filter(|ty| ty.is_type_witness())
            .cloned()
            .unwrap_or(*return_type)
    } else {
        *return_type
    };
    Some(FunctionSignature {
        parameters,
        return_type,
    })
}
