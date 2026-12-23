//! Resolve call targets after concrete trait eligibility is known.
use super::*;

#[derive(Default)]
pub(super) struct CallableDefinitions {
    pub(super) declarations: DeclarationTypeResolver,
    pub(super) functions: HashMap<String, DefId>,
    pub(super) methods: Vec<MethodDefinition>,
    pub(super) host_aliases: HashMap<String, String>,
    pub(super) path_aliases: HashMap<String, String>,
}

pub(super) struct MethodDefinition {
    pub(super) source: SourceMethodId,
    pub(super) owner: String,
    pub(super) trait_name: Option<String>,
    pub(super) name: String,
    pub(super) definition: DefId,
}

impl CallableDefinitions {
    pub(super) fn trait_method(&self, target: &Type, required: &Type, name: &str) -> Option<DefId> {
        let source = self
            .declarations
            .source_trait_method(target, required, name)?;
        self.methods
            .iter()
            .find(|method| method.source == source)
            .map(|method| method.definition)
    }

    fn selected_trait_method(&self, target: &Type, name: &str) -> Option<DefId> {
        let candidates = self.declarations.member_candidates(target, name)?;
        let eligible = candidates
            .iter()
            .filter(|(_, result)| *result == TraitObligation::Satisfied)
            .collect::<Vec<_>>();
        let [(required, _)] = eligible.as_slice() else {
            return None;
        };
        self.trait_method(target, required, name)
    }
    pub(super) fn resolve_member_call(
        &self,
        callee: &Expr,
        arguments: &[Expr],
        call_result: Option<&Type>,
        expression_ids: &ExpressionIdentityMap,
        results: &TypeckResults,
    ) -> Option<DefId> {
        let Expr::Member { object, name, .. } = callee else {
            return None;
        };
        let receiver = results.expression_type(expression_ids.get(object)?)?;
        let receiver = self.declarations.member_target(receiver, name);
        let arguments = arguments
            .iter()
            .map(|argument| {
                results
                    .expression_type(expression_ids.get(argument)?)
                    .cloned()
            })
            .collect::<Option<Vec<_>>>()?;
        let candidates = self.declarations.member_call_candidates_with_result(
            receiver,
            name,
            &arguments,
            call_result,
        );
        let [(required, _)] = candidates.as_slice() else {
            return None;
        };
        self.trait_method(receiver, required, name)
    }

    pub(super) fn resolve(
        &self,
        callee: &Expr,
        expression_ids: &ExpressionIdentityMap,
        results: &TypeckResults,
        namespace: &[String],
        self_type: Option<&str>,
    ) -> Option<DefId> {
        let source_name = match callee {
            Expr::Variable { name, .. } => Some(name.clone()),
            Expr::Path { segments, .. } | Expr::GenericPath { segments, .. } => {
                Some(segments.join("::"))
            }
            _ => None,
        };
        if let Some(name) = source_name
            && let Some(path) = self.declarations.function_path(&name, namespace)
            && let Some(definition) = self.functions.get(&path)
        {
            return Some(*definition);
        }
        match callee {
            Expr::Variable { name, .. } => self
                .functions
                .get(&self.resolve_path(namespace, self_type, name))
                .copied(),
            Expr::Path { segments, .. } | Expr::GenericPath { segments, .. } => {
                let path = self.resolve_path(namespace, self_type, &segments.join("::"));
                if let Some(definition) = self.functions.get(&path) {
                    return Some(*definition);
                }
                let (owner, name) = path.rsplit_once("::")?;
                let arguments = match callee {
                    Expr::GenericPath {
                        owner_arguments, ..
                    } => owner_arguments.clone(),
                    _ => Vec::new(),
                };
                let target = self.declarations.resolve(
                    &Type::Named {
                        name: owner.to_owned(),
                        arguments,
                    },
                    namespace,
                );
                if let Some(definition) = self.selected_trait_method(&target, name) {
                    return Some(definition);
                }
                let owner = match &target {
                    Type::Named { name, .. } => name.as_str(),
                    _ => owner,
                };
                let inherent = unique_method(self.methods.iter().filter(|method| {
                    method.owner == owner && method.name == name && method.trait_name.is_none()
                }));
                inherent.or_else(|| {
                    unique_method(self.methods.iter().filter(|method| {
                        method.owner == owner
                            && method.name == name
                            && method.trait_name.as_ref().is_some_and(|required| {
                                self.declarations
                                    .member_candidate_available(&target, name, required)
                            })
                    }))
                })
            }
            Expr::QualifiedPath {
                target,
                trait_name,
                trait_arguments,
                member,
                ..
            } => {
                let target = if matches!(target, Type::Named { name, .. } if name == "Self") {
                    Type::named(self_type?)
                } else {
                    target.clone()
                };
                let target = self.declarations.resolve(&target, namespace);
                let required = self.declarations.resolve(
                    &Type::Named {
                        name: trait_name.clone(),
                        arguments: trait_arguments.clone(),
                    },
                    namespace,
                );
                let required = self
                    .declarations
                    .trait_instance(&target, &required)
                    .unwrap_or(required);
                self.trait_method(&target, &required, member)
            }
            Expr::Member { object, name, .. } => {
                let receiver = results.expression_type(expression_ids.get(object)?)?;
                let (receiver, _) = self.declarations.resolve_member_target(receiver, name);
                if self.declarations.has_field(&receiver, name) {
                    return None;
                }
                if let Some(definition) = self.selected_trait_method(&receiver, name) {
                    return Some(definition);
                }
                let Type::Named { name: owner, .. } = &receiver else {
                    return None;
                };
                let inherent = self.methods.iter().filter(|method| {
                    &method.owner == owner && method.name == *name && method.trait_name.is_none()
                });
                unique_method(inherent).or_else(|| {
                    unique_method(self.methods.iter().filter(|method| {
                        &method.owner == owner
                            && method.name == *name
                            && method.trait_name.as_ref().is_some_and(|required| {
                                self.declarations
                                    .member_candidate_available(&receiver, name, required)
                            })
                    }))
                })
            }
            _ => None,
        }
    }

    pub(super) fn resolve_host(
        &self,
        callee: &Expr,
        host_functions: &HashMap<String, FunctionSignature>,
        namespace: &[String],
        self_type: Option<&str>,
    ) -> Option<String> {
        let name = match callee {
            Expr::Variable { name, .. } => contextual_name(
                &self.declarations.packages,
                namespace,
                SourceId::UNKNOWN,
                self_type,
                name,
            ),
            Expr::Path { segments, .. } => contextual_name(
                &self.declarations.packages,
                namespace,
                SourceId::UNKNOWN,
                self_type,
                &segments.join("::"),
            ),
            _ => return None,
        };
        self.host_aliases
            .get(&name)
            .cloned()
            .or_else(|| host_functions.contains_key(&name).then_some(name))
    }

    pub(super) fn resolve_untyped_member(&self, callee: &Expr) -> Option<DefId> {
        let Expr::Member { name, .. } = callee else {
            return None;
        };
        unique_method(self.methods.iter().filter(|method| method.name == *name))
    }

    pub(super) fn resolve_path(
        &self,
        namespace: &[String],
        self_type: Option<&str>,
        name: &str,
    ) -> String {
        let name = contextual_name(
            &self.declarations.packages,
            namespace,
            SourceId::UNKNOWN,
            self_type,
            name,
        );
        let alias = self
            .path_aliases
            .iter()
            .filter(|(alias, _)| name == alias.as_str() || name.starts_with(&format!("{alias}::")))
            .max_by_key(|(alias, _)| alias.len());
        match alias {
            Some((alias, target)) => format!("{target}{}", &name[alias.len()..]),
            None => name,
        }
    }
}

pub(super) fn unique_method<'a>(
    mut methods: impl Iterator<Item = &'a MethodDefinition>,
) -> Option<DefId> {
    let first = methods.next()?.definition;
    methods.next().is_none().then_some(first)
}
