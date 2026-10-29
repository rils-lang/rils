//! Materialize dynamic trait entry points for concrete types seen by lowering.
use super::*;

impl FunctionLowerer<'_> {
    pub(super) fn remember_concrete_type(&self, ty: &Type) {
        self.remember_type(ty, &mut HashSet::new());
    }

    fn remember_type(&self, ty: &Type, ancestors: &mut HashSet<String>) {
        match ty {
            Type::Named { name, arguments } => {
                if ty.is_concrete_type() {
                    if !self
                        .generated
                        .concrete_types
                        .borrow_mut()
                        .insert(ty.clone())
                    {
                        return;
                    }
                    // A field's concrete instance may never appear as an
                    // expression (for example, an inactive enum variant).
                    if ancestors.insert(name.clone()) {
                        for definition in self.type_definitions {
                            let (owner, parameters, fields) = match definition {
                                HirTypeDefinition::Struct {
                                    name,
                                    generic_parameters,
                                    fields,
                                    ..
                                } => (
                                    name,
                                    generic_parameters,
                                    fields
                                        .iter()
                                        .map(|field| &field.type_annotation)
                                        .collect::<Vec<_>>(),
                                ),
                                HirTypeDefinition::Enum {
                                    name,
                                    generic_parameters,
                                    variants,
                                } => (
                                    name,
                                    generic_parameters,
                                    variants
                                        .iter()
                                        .flat_map(|variant| match variant {
                                            crate::ast::EnumVariant::Unit { .. } => vec![],
                                            crate::ast::EnumVariant::Tuple { fields, .. } => {
                                                fields.iter().collect()
                                            }
                                            crate::ast::EnumVariant::Record { fields, .. } => {
                                                fields
                                                    .iter()
                                                    .map(|field| &field.type_annotation)
                                                    .collect()
                                            }
                                        })
                                        .collect(),
                                ),
                            };
                            if owner == name {
                                let bindings = parameters
                                    .iter()
                                    .map(|parameter| parameter.name.clone())
                                    .zip(arguments.iter().cloned())
                                    .collect();
                                for field in fields {
                                    self.remember_type(&field.substitute(&bindings), ancestors);
                                }
                            }
                        }
                        ancestors.remove(name);
                    }
                }
                for argument in arguments {
                    self.remember_type(argument, ancestors);
                }
            }
            Type::Option(inner)
            | Type::Slice(inner)
            | Type::Reference { inner, .. }
            | Type::Array { element: inner, .. } => self.remember_type(inner, ancestors),
            Type::Tuple(items) => {
                for item in items {
                    self.remember_type(item, ancestors);
                }
            }
            Type::Result(ok, error) => {
                self.remember_type(ok, ancestors);
                self.remember_type(error, ancestors);
            }
            Type::Function {
                parameters,
                return_type,
            } => {
                for parameter in parameters.iter().flatten() {
                    self.remember_type(parameter, ancestors);
                }
                self.remember_type(return_type, ancestors);
            }
            _ => {}
        }
    }

    pub(super) fn instantiate_trait_tables(
        &self,
        iterators: &mut HashMap<String, HirIteratorMethods>,
        implementations: &mut Vec<HirTraitImplementation>,
    ) -> Result<(), CompileError> {
        let copy_templates = implementations
            .iter()
            .filter(|implementation| implementation.trait_name == "Copy")
            .cloned()
            .collect::<Vec<_>>();
        // Generic markers are materialized by exact instance, just like methods.
        implementations.retain(|implementation| {
            implementation.trait_name != "Copy"
                || !self
                    .type_definitions
                    .iter()
                    .any(|definition| match definition {
                        HirTypeDefinition::Struct {
                            name,
                            generic_parameters,
                            ..
                        }
                        | HirTypeDefinition::Enum {
                            name,
                            generic_parameters,
                            ..
                        } => name == &implementation.target && !generic_parameters.is_empty(),
                    })
        });
        let mut templates = implementations
            .iter()
            .filter(|implementation| {
                implementation
                    .methods
                    .values()
                    .any(|id| self.generated.templates.contains_key(id))
            })
            .cloned()
            .collect::<Vec<_>>();
        templates.sort_by(|left, right| {
            (&left.target, &left.trait_name).cmp(&(&right.target, &right.trait_name))
        });
        implementations.retain(|implementation| {
            !implementation
                .methods
                .values()
                .any(|id| self.generated.templates.contains_key(id))
        });
        iterators.retain(|_, methods| {
            !methods
                .into_iter
                .into_iter()
                .chain(methods.next)
                .any(|id| self.generated.templates.contains_key(&id))
        });
        let mut visited = HashSet::new();
        loop {
            let mut pending = self
                .generated
                .concrete_types
                .borrow()
                .iter()
                .filter(|ty| !visited.contains(*ty))
                .cloned()
                .collect::<Vec<_>>();
            pending.sort_by_key(ToString::to_string);
            if pending.is_empty() {
                break;
            }
            for target in pending {
                visited.insert(target.clone());
                let Type::Named { name, .. } = &target else {
                    continue;
                };
                for template in copy_templates
                    .iter()
                    .filter(|template| template.target == *name)
                {
                    if self.declaration_types.implements_trait(&target, "Copy")
                        && !implementations.iter().any(|entry| {
                            entry.trait_name == "Copy" && entry.target == target.to_string()
                        })
                    {
                        let mut entry = template.clone();
                        entry.target = target.to_string();
                        implementations.push(entry);
                    }
                }
                for template in templates.iter().filter(|template| template.target == *name) {
                    let Some(declaration) = template
                        .methods
                        .values()
                        .find_map(|id| self.generated.templates.get(id))
                    else {
                        continue;
                    };
                    let mut bindings = HashMap::new();
                    let expected =
                        self.signature_type(declaration.self_type.as_ref().expect("method owner"));
                    if crate::types::infer_generic_arguments(&expected, &target, &mut bindings)
                        .is_err()
                    {
                        continue;
                    }
                    let Some(required) = declaration
                        .trait_type
                        .as_ref()
                        .map(|ty| self.signature_type(ty).substitute(&bindings))
                    else {
                        continue;
                    };
                    let required = self
                        .declaration_types
                        .trait_instance(&target, &required)
                        .unwrap_or(required);
                    if self.declaration_types.trait_obligation(&target, &required)
                        != rils_frontend::semantic::TraitObligation::Satisfied
                    {
                        continue;
                    }
                    let mut implementation = template.clone();
                    implementation.target = target.to_string();
                    implementation.trait_name = required.to_string();
                    let mut methods = template.methods.iter().collect::<Vec<_>>();
                    methods.sort_by_key(|(name, _)| *name);
                    implementation.methods.clear();
                    for (member, id) in methods {
                        if let Some(declaration) = self.generated.templates.get(id) {
                            // A method with its own type parameters has no single dynamic entry.
                            if declaration.generic_parameters.len()
                                != declaration.owner_parameter_count
                            {
                                continue;
                            }
                            let expected = self.signature_type(
                                declaration.self_type.as_ref().expect("method owner"),
                            );
                            if crate::types::infer_generic_arguments(
                                &expected,
                                &target,
                                &mut HashMap::new(),
                            )
                            .is_err()
                            {
                                continue;
                            }
                        }
                        let id = self.instantiate_with_owner(
                            *id,
                            &[],
                            None,
                            &[],
                            Some(&target),
                            self.generated
                                .templates
                                .get(id)
                                .map_or(Span::default(), |declaration| declaration.name_span),
                        )?;
                        implementation.methods.insert(member.clone(), id);
                        match (template.trait_name.as_str(), member.as_str()) {
                            ("Iterator", "next") => {
                                iterators.entry(target.to_string()).or_default().next = Some(id)
                            }
                            ("IntoIterator", "into_iter") => {
                                iterators.entry(target.to_string()).or_default().into_iter =
                                    Some(id)
                            }
                            _ => {}
                        }
                    }
                    if !implementation.methods.is_empty() {
                        implementations.push(implementation);
                    }
                }
            }
        }
        Ok(())
    }
}
