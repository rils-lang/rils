//! Describe a trait selection using the same contracts and impl matcher as type checking.
use super::*;
use crate::analysis::{MethodHover, SelectedMethod, trait_detail, trait_method_detail};
use crate::{Span, SymbolKind};

impl DeclarationTypeResolver {
    pub fn builtin_trait_detail(name: &str) -> Option<String> {
        let decl = traits::builtin_trait_contract(name)?;
        Some(trait_detail(
            name,
            &decl.parameters,
            &decl.bounds,
            &decl.associated_types,
            &decl.methods,
        ))
    }

    fn method_contract(&self, required: &Type, member: &str) -> Option<&crate::ast::TraitMethod> {
        let Type::Named { name, .. } = required else {
            return None;
        };
        self.traits
            .get(name)
            .or_else(|| traits::builtin_trait_contract(name))?
            .methods
            .iter()
            .find(|method| method.name == member)
    }

    pub(crate) fn trait_member_symbol(
        &self,
        required: &Type,
        member: &str,
    ) -> Option<(SymbolKind, Option<Span>)> {
        let Type::Named { name, .. } = required else {
            return None;
        };
        let decl = self.traits.get(name);
        if let Some(method) = self.method_contract(required, member) {
            return Some((SymbolKind::Method, decl.map(|_| method.name_span)));
        }
        let associated = decl?.associated_types.iter().find(|ty| ty.name == member)?;
        Some((SymbolKind::Type, Some(associated.name_span)))
    }

    fn dot_method_trait(
        &self,
        target: &Type,
        member: &str,
        arguments: &[Type],
        bounds: &[(Type, String, Type)],
    ) -> Option<Type> {
        if self.has_inherent_method(target, member) || self.has_field(target, member) {
            return None;
        }
        let bounded: Vec<_> = bounds
            .iter()
            .filter(|(_, name, _)| name == member)
            .collect();
        if let [candidate] = bounded.as_slice() {
            return Some(candidate.0.clone());
        }
        if !bounded.is_empty() {
            return None;
        }
        let candidates = self.member_candidates(target, member)?;
        if let [(required, TraitObligation::Satisfied)] = candidates.as_slice() {
            return Some(required.clone());
        }
        let candidates = self.member_call_candidates(target, member, arguments);
        let [(required, _)] = candidates.as_slice() else {
            return None;
        };
        Some(required.clone())
    }

    pub(crate) fn select_method_at_call(
        &self,
        target: Option<&Type>,
        required: Option<&Type>,
        member: &str,
        arguments: &[Type],
        result: Option<&Type>,
        bounds: &[(Type, String, Type)],
    ) -> Option<SelectedMethod> {
        let target = target.filter(|ty| ty.is_type_witness());
        let dot = required.is_none();
        if dot
            && let Some(target) = target
            && let Some(selection) = self.inherent_call(target, member, arguments, result)
        {
            return Some(selection);
        }
        let required = match required {
            Some(required) => required.clone(),
            None => self.dot_method_trait(target?, member, arguments, bounds)?,
        };
        let Type::Named { name, .. } = &required else {
            return None;
        };
        let method = self.method_contract(&required, member)?;
        let builtin_trait = (!self.traits.contains_key(name))
            .then(|| crate::standard_library::builtin_named_declaration(name))
            .flatten();
        let documentation = builtin_trait
            .and_then(|decl| decl.member(member))
            .map_or("", |method| method.documentation.trim());
        let signature = trait_method_detail(method);
        let self_parameter = Type::Variable("Self".into());
        let self_type = target.unwrap_or(&self_parameter);
        let required = self
            .trait_instance(self_type, &required)
            .unwrap_or(required);
        let source_trait = builtin_trait.is_none();
        let (call, inferred) =
            self.trait_call_signature(method, &required, self_type, dot, arguments, result)?;
        let mut selection = SelectedMethod {
            self_type: target.cloned(),
            trait_type: Some(required.clone()),
            hover: MethodHover {
                owner: builtin_trait.map_or_else(|| required.to_string(), builtin_path),
                detail: signature.clone(),
                documentation,
            },
            definition: source_trait.then_some(method.name_span),
            signature: call,
        };
        if let Some(target) = target {
            if self.trait_obligation(target, &required) == TraitObligation::Satisfied {
                self.describe_method_impl(&mut selection, target, &required, member, &signature)?;
            } else if bounds
                .iter()
                .any(|(bound, name, _)| name == member && *bound == required)
            {
                selection
                    .hover
                    .detail
                    .push_str(&format!("\n\nSelf = {}", self.display(target)));
            }
        }
        let mut bindings: Vec<_> = method
            .generic_parameters
            .iter()
            .map(|p| &p.name)
            .filter_map(|name| {
                inferred
                    .get(name)
                    .map(|ty| format!("{name} = {}", self.display(ty)))
            })
            .collect();
        if let Some((declared, actual)) = method.return_type.as_ref().zip(result)
            && actual.is_concrete_type()
            && contains_projection(declared)
        {
            bindings.push(format!("{declared} = {}", self.display(actual)));
        }
        if !bindings.is_empty() {
            selection
                .hover
                .detail
                .push_str(&format!("\n\n{}", bindings.join(", ")));
        }
        Some(selection)
    }

    fn describe_method_impl(
        &self,
        selection: &mut SelectedMethod,
        target: &Type,
        required: &Type,
        member: &str,
        signature: &str,
    ) -> Option<()> {
        let hover = &mut selection.hover;
        hover.owner = self.method_owner_path(target);
        let mut matches = self.implementations.iter().filter_map(|decl| {
            let bindings = self.implementation_bindings(decl, target, Some(required))?;
            Some((decl, bindings))
        });
        if let Some((decl, bindings)) = matches.next() {
            if matches.next().is_some() {
                return None;
            }
            if decl.derive_origin.is_none()
                && let Some((_, span)) = decl.method_locations.get(member)
                && !span.source.is_generated()
            {
                selection.definition = Some(*span);
            }
            let params = decl
                .parameters
                .iter()
                .map(|p| ImplParameter {
                    name: &p.name,
                    is_const: p.is_const,
                    bounds: p.bounds.iter().map(ToString::to_string).collect(),
                    binding: bindings.get(&p.name),
                })
                .collect();
            hover.detail = impl_detail(
                params,
                &decl.trait_type.to_string(),
                &decl.target.to_string(),
                signature,
            );
        } else if let Some((implementation, bindings)) =
            self.builtin_trait_implementation(target, required)
        {
            let owner = rils_builtins::builtin(implementation.type_name)?;
            let mut params: Vec<_> = owner
                .type_parameters
                .iter()
                .map(|&name| {
                    let bounds = implementation
                        .requirements
                        .iter()
                        .filter(|&&(parameter, _)| parameter == name)
                        .map(|&(_, bound)| bound.to_owned())
                        .collect();
                    ImplParameter {
                        name,
                        is_const: false,
                        bounds,
                        binding: bindings.get(name),
                    }
                })
                .collect();
            let variables: Vec<_> = owner
                .type_parameters
                .iter()
                .map(|&name| Type::Variable(name.into()))
                .collect();
            let template = if let Some(sequence) = owner.structural_sequence {
                sequence.type_pattern()
            } else {
                Type::from_builtin_name(owner.path, &variables).unwrap_or_else(|| Type::Named {
                    name: owner.path.into(),
                    arguments: variables.clone(),
                })
            };
            if let Type::ArrayParameter { length, .. } = &template {
                params.push(ImplParameter {
                    name: length,
                    is_const: true,
                    bounds: Vec::new(),
                    binding: bindings.get(length.as_str()),
                });
            }
            let generics = owner
                .type_parameters
                .iter()
                .copied()
                .zip(variables)
                .collect();
            let trait_type = Type::Named {
                name: implementation.trait_name.into(),
                arguments: implementation
                    .trait_arguments
                    .iter()
                    .map(|arg| {
                        crate::standard_library::resolve_member_pattern(*arg, &template, &generics)
                    })
                    .collect(),
            };
            hover.detail = impl_detail(
                params,
                &trait_type.to_string(),
                &template.to_string(),
                signature,
            );
        } else {
            // Structural capabilities and generic bounds need not own a named impl.
            hover.detail = format!("{signature}\n\nSelf = {}", self.display(target));
        }
        Some(())
    }

    pub(super) fn method_owner_path(&self, target: &Type) -> String {
        if let Type::Named { name, .. } = target
            && self.is_declared_type(name)
        {
            return if name.starts_with("crate::") {
                name.clone()
            } else {
                format!("crate::{name}")
            };
        }
        if let Some((owner, _)) = crate::standard_library::builtin_type_arguments(target)
            && owner.structural_sequence.is_none()
        {
            return builtin_path(owner);
        }
        self.display(target)
    }
}

fn contains_projection(ty: &Type) -> bool {
    matches!(ty, Type::Associated { .. })
        || defaults::type_children(ty)
            .into_iter()
            .any(contains_projection)
}

fn builtin_path(declaration: &rils_builtins::BuiltinDeclaration) -> String {
    match declaration.declaring_module() {
        Some(module) if !declaration.path.contains("::") => {
            format!("{module}::{}", declaration.path)
        }
        _ => declaration.path.into(),
    }
}

struct ImplParameter<'a> {
    name: &'a str,
    is_const: bool,
    bounds: Vec<String>,
    binding: Option<&'a Type>,
}

fn impl_detail(
    params: Vec<ImplParameter<'_>>,
    required: &str,
    target: &str,
    signature: &str,
) -> String {
    let mut detail = String::from("impl");
    if !params.is_empty() {
        let names = params
            .iter()
            .map(|p| {
                if p.is_const {
                    format!("const {}: usize", p.name)
                } else {
                    p.name.to_owned()
                }
            })
            .collect::<Vec<_>>();
        detail.push_str(&format!("<{}>", names.join(", ")));
    }
    detail.push_str(&format!(" {required} for {target}\n{signature}"));
    if params.iter().any(|p| !p.bounds.is_empty()) {
        detail.push_str("\nwhere");
        for p in params.iter().filter(|p| !p.bounds.is_empty()) {
            detail.push_str(&format!("\n    {}: {},", p.name, p.bounds.join(" + ")));
        }
    }
    let bindings: Vec<_> = params
        .iter()
        .filter_map(|p| p.binding.map(|ty| format!("{} = {ty}", p.name)))
        .collect();
    if !bindings.is_empty() {
        detail.push_str(&format!("\n\n{}", bindings.join(", ")));
    }
    detail
}
