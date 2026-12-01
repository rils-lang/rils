//! Receiver ownership follows the selected declaration, including trait identity.
use super::*;
use rils_builtins::ReceiverMode;

pub(crate) struct SourceMethodInstance {
    pub definition: crate::Span,
    pub bindings: HashMap<String, Type>,
    pub missing_bounds: Vec<(Type, Type)>,
}

#[derive(Clone, Debug)]
pub(super) struct InherentImplementation {
    pub parameters: Vec<crate::ast::GenericParameter>,
    pub target: Type,
    pub methods: HashMap<String, super::method_signature::InherentMethod>,
    pub module: Vec<String>,
}

impl InherentImplementation {
    fn method_bindings(
        &self,
        declarations: &DeclarationTypeResolver,
        target: &Type,
        member: &str,
    ) -> Option<(
        &super::method_signature::InherentMethod,
        HashMap<String, Type>,
    )> {
        // An inference hole can unify with any type. It does not identify an impl owner.
        if matches!(
            target,
            Type::Unknown | Type::Variable(_) | Type::BoundVariable { .. }
        ) {
            return None;
        }
        let method = self.methods.get(member)?;
        let mut matcher = super::impl_matching::ImplMatcher::new(&self.parameters);
        if !matcher.matches(&declarations.resolve(&self.target, &self.module), target)
            || self
                .parameters
                .iter()
                .any(|p| !p.bounds.is_empty() && !matcher.bindings.contains_key(&p.name))
        {
            return None;
        }
        Some((method, matcher.bindings))
    }

    fn requirements<'a>(
        &'a self,
        declarations: &'a DeclarationTypeResolver,
        bindings: &'a HashMap<String, Type>,
    ) -> impl Iterator<Item = (&'a Type, Type)> {
        self.parameters.iter().flat_map(move |parameter| {
            parameter.bounds.iter().map(move |bound| {
                (
                    &bindings[&parameter.name],
                    declarations
                        .resolve(bound, &self.module)
                        .substitute(bindings),
                )
            })
        })
    }

    pub(super) fn matching_method(
        &self,
        declarations: &DeclarationTypeResolver,
        target: &Type,
        member: &str,
    ) -> Option<(
        &super::method_signature::InherentMethod,
        HashMap<String, Type>,
    )> {
        let (method, bindings) = self.method_bindings(declarations, target, member)?;
        let eligible = self
            .requirements(declarations, &bindings)
            .all(|(actual, bound)| {
                declarations.trait_obligation(actual, &bound) == TraitObligation::Satisfied
            });
        eligible.then_some((method, bindings))
    }
}

impl DeclarationTypeResolver {
    /// A unique declaration can provide a signature before an omitted owner
    /// argument is known. Its obligations must be checked after inference.
    pub(crate) fn inherent_method_template(
        &self,
        target: &Type,
        member: &str,
    ) -> Option<SourceMethodInstance> {
        let mut candidates = self.inherent_methods.iter().filter_map(|decl| {
            decl.methods.get(member)?;
            let (method, bindings) = decl.method_bindings(self, target, member).or_else(|| {
                // A bare owner can name a concrete specialization such as Wrap<i32>.
                // Only the omitted arguments may be inferred in this direction.
                let pattern = self.resolve(&decl.target, &decl.module);
                let mut inferred = HashMap::new();
                crate::types::infer_generic_arguments(target, &pattern, &mut inferred).ok()?;
                inferred.retain(|name, ty| name.starts_with('#') && ty.is_concrete_type());
                if inferred.is_empty() {
                    return None;
                }
                decl.method_bindings(self, &target.substitute(&inferred), member)
            })?;
            Some((method.definition, decl, bindings))
        });
        let (span, decl, bindings) = candidates.next()?;
        if candidates.next().is_some() {
            return None;
        }
        let missing = decl
            .requirements(self, &bindings)
            .filter(|(actual, required)| {
                self.trait_obligation(actual, required) != TraitObligation::Satisfied
            })
            .map(|(actual, bound)| (actual.clone(), bound))
            .collect();
        Some(SourceMethodInstance {
            definition: span,
            bindings,
            missing_bounds: missing,
        })
    }
}

pub(super) fn source_receiver(parameters: &[crate::ast::Parameter]) -> Option<ReceiverMode> {
    let receiver = parameters
        .first()
        .filter(|parameter| parameter.name == "self")?;
    Some(match receiver.type_annotation {
        Some(Type::Reference { mutable: true, .. }) => ReceiverMode::Mutable,
        Some(Type::Reference { mutable: false, .. }) => ReceiverMode::Shared,
        _ => ReceiverMode::Owned,
    })
}

impl DeclarationTypeResolver {
    /// Recover Self from the first argument of a trait-qualified call. An
    /// owned receiver can itself be a reference and keeps that reference.
    pub(crate) fn trait_call_self<'a>(
        &self,
        required: &Type,
        member: &str,
        argument: &'a Type,
    ) -> Option<&'a Type> {
        Some(
            match (self.trait_receiver_mode(required, member)?, argument) {
                (ReceiverMode::Shared | ReceiverMode::Mutable, Type::Reference { inner, .. }) => {
                    inner
                }
                _ => argument,
            },
        )
    }

    pub fn trait_receiver_mode(&self, required: &Type, member: &str) -> Option<ReceiverMode> {
        let Type::Named { name, .. } = required else {
            return None;
        };
        if let Some(declaration) = self.traits.get(name) {
            let method = declaration
                .methods
                .iter()
                .find(|method| method.name == member)?;
            return source_receiver(&method.parameters);
        }
        crate::standard_library::builtin_trait_name(name)
            .and_then(|owner| rils_builtins::builtin_member(owner, member))
            .and_then(|method| method.receiver)
    }

    /// Select by the concrete receiver and full trait instance. A missing or
    /// ambiguous method has no ownership effect inferred from its spelling.
    pub(crate) fn member_receiver_mode(
        &self,
        receiver: &Type,
        member: &str,
        arguments: Option<&[Type]>,
    ) -> Option<ReceiverMode> {
        let target = self.member_target(receiver, member);
        if self.has_field(target, member) {
            return None;
        }
        let mut methods = self.inherent_methods.iter().filter_map(|implementation| {
            implementation
                .matching_method(self, target, member)
                .map(|(method, _)| method.receiver)
        });
        if let Some(mode) = methods.next() {
            return methods.next().is_none().then_some(mode).flatten();
        }
        if let Some((_, mode)) = self.builtin_impl_method(receiver, None, member) {
            return Some(mode);
        }
        if let Type::BoundVariable { bounds, .. } = target {
            let candidates = self.bound_member_candidates(bounds, target, member);
            let [(required, _)] = candidates.as_slice() else {
                return None;
            };
            return self.trait_receiver_mode(required, member);
        }
        if let Some(candidates) = self.member_candidates(target, member) {
            let mut eligible = candidates
                .iter()
                .filter(|(_, result)| *result == TraitObligation::Satisfied);
            if let Some((required, _)) = eligible.next() {
                return if eligible.next().is_none() {
                    self.trait_receiver_mode(required, member)
                } else {
                    None
                };
            }
            if let Some(arguments) = arguments {
                let candidates = self.member_call_candidates(target, member, arguments);
                let [(required, _)] = candidates.as_slice() else {
                    return None;
                };
                return self.trait_receiver_mode(required, member);
            }
            return None;
        }
        if !matches!(target, Type::Named { name, .. } if self.is_declared_type(name)) {
            return crate::standard_library::builtin_receiver_mode(receiver, member);
        }
        None
    }
}
