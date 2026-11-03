//! Materialize trait instances whose arguments are known at a use site.
use super::*;

impl FunctionLowerer<'_> {
    pub(super) fn remember_trait_instance(&self, target: &Type, required: &Type) {
        let required = self
            .declaration_types
            .trait_instance(target, required)
            .unwrap_or_else(|| required.clone());
        if target.is_concrete_type() && required.is_concrete_type() {
            self.remember_concrete_type(target);
            self.generated
                .trait_instances
                .borrow_mut()
                .insert((target.clone(), required));
        }
    }

    pub(super) fn instantiate_observed_traits(
        &self,
        implementations: &mut Vec<HirTraitImplementation>,
        visited: &mut HashSet<(Type, Type)>,
    ) -> Result<(), CompileError> {
        loop {
            let mut pending = self
                .generated
                .trait_instances
                .borrow()
                .iter()
                .filter(|entry| !visited.contains(*entry))
                .cloned()
                .collect::<Vec<_>>();
            pending.sort_by_key(|(target, required)| (target.to_string(), required.to_string()));
            if pending.is_empty() {
                return Ok(());
            }
            for (target, required) in pending {
                visited.insert((target.clone(), required.clone()));
                if implementations.iter().any(|entry| {
                    entry.target == target.to_string() && entry.trait_name == required.to_string()
                }) {
                    continue;
                }
                let Type::Named { name: owner, .. } = &target else {
                    continue;
                };
                let Some(template) = self
                    .declaration_types
                    .trait_implementation_template(&target, &required)
                else {
                    continue;
                };
                let mut callables = self
                    .trait_callables
                    .iter()
                    .filter(|((name, trait_name, _), _)| {
                        name == owner && *trait_name == template.to_string()
                    })
                    .collect::<Vec<_>>();
                callables.sort_by_key(|((_, _, member), _)| member.as_str());
                let Some((_, first)) = callables.first() else {
                    continue;
                };
                let source = first.source;
                let mut methods = HashMap::new();
                for ((_, _, member), callable) in callables {
                    if self
                        .generated
                        .templates
                        .get(&callable.function)
                        .is_some_and(|declaration| {
                            declaration.generic_parameters.len()
                                != declaration.owner_parameter_count
                        })
                    {
                        continue;
                    }
                    let Some(Type::Function {
                        parameters: Some(mut parameters),
                        return_type,
                    }) = self
                        .declaration_types
                        .trait_member_type(&required, &target, member)
                    else {
                        continue;
                    };
                    if let Type::Named { name, .. } = &required
                        && !self.declaration_types.is_declared_type(name)
                        && let Some(receiver) = callable.receiver
                    {
                        parameters.insert(
                            0,
                            match receiver {
                                ReceiverMode::Owned => target.clone(),
                                ReceiverMode::Reference { mutable } => Type::Reference {
                                    mutable,
                                    inner: Box::new(target.clone()),
                                },
                            },
                        );
                    }
                    let function = self.instantiate_with_owner(
                        callable.function,
                        &parameters,
                        Some(&return_type),
                        &[],
                        Some(&target),
                        self.generated
                            .templates
                            .get(&callable.function)
                            .map_or(Span::default(), |declaration| declaration.name_span),
                    )?;
                    methods.insert(member.clone(), function);
                }
                implementations.push(HirTraitImplementation {
                    source,
                    target: target.to_string(),
                    trait_name: required.to_string(),
                    methods,
                    generic_methods: Vec::new(),
                });
            }
        }
    }
}
