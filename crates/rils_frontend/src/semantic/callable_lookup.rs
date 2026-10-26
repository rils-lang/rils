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
    pub(super) owner: String,
    pub(super) trait_name: Option<String>,
    pub(super) name: String,
    pub(super) definition: DefId,
}

impl CallableDefinitions {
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
                    Expr::GenericPath { arguments, .. } => arguments.clone(),
                    _ => Vec::new(),
                };
                let target = self.declarations.resolve(
                    &Type::Named {
                        name: owner.to_owned(),
                        arguments,
                    },
                    namespace,
                );
                let owner = match &target {
                    Type::Named { name, .. } => name.as_str(),
                    _ => owner,
                };
                let inherent = unique_method(self.methods.iter().filter(|method| {
                    owner_matches(&method.owner, owner)
                        && method.name == name
                        && method.trait_name.is_none()
                }));
                inherent.or_else(|| {
                    unique_method(self.methods.iter().filter(|method| {
                        owner_matches(&method.owner, owner)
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
                member,
                ..
            } => {
                let Type::Named { name: owner, .. } = target else {
                    return None;
                };
                let owner = contextual_name(namespace, self_type, owner);
                let trait_name = contextual_name(namespace, self_type, trait_name);
                unique_method(self.methods.iter().filter(|method| {
                    owner_matches(&method.owner, &owner)
                        && method.trait_name.as_deref() == Some(trait_name.as_str())
                        && method.name == *member
                }))
            }
            Expr::Member { object, name, .. } => {
                let receiver = results.expression_type(expression_ids.get(object)?)?;
                let receiver = match receiver {
                    Type::Reference { inner, .. } => inner.as_ref(),
                    receiver => receiver,
                };
                if self.declarations.has_field(receiver, name) {
                    return None;
                }
                let Type::Named { name: owner, .. } = receiver else {
                    return None;
                };
                let owner = contextual_name(namespace, self_type, owner);
                let inherent = self.methods.iter().filter(|method| {
                    owner_matches(&method.owner, &owner)
                        && method.name == *name
                        && method.trait_name.is_none()
                });
                unique_method(inherent).or_else(|| {
                    unique_method(self.methods.iter().filter(|method| {
                        owner_matches(&method.owner, &owner)
                            && method.name == *name
                            && method.trait_name.as_ref().is_some_and(|required| {
                                self.declarations
                                    .member_candidate_available(receiver, name, required)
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
            Expr::Variable { name, .. } => contextual_name(namespace, self_type, name),
            Expr::Path { segments, .. } => {
                contextual_name(namespace, self_type, &segments.join("::"))
            }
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
        let name = contextual_name(namespace, self_type, name);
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

pub(super) fn owner_matches(candidate: &str, requested: &str) -> bool {
    candidate == requested
        || (!requested.contains("::") && candidate.ends_with(&format!("::{requested}")))
}

pub(super) fn unique_method<'a>(
    mut methods: impl Iterator<Item = &'a MethodDefinition>,
) -> Option<DefId> {
    let first = methods.next()?.definition;
    methods.next().is_none().then_some(first)
}
