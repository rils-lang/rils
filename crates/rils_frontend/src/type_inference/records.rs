//! Record constructors resolve the declaration path before inferring fields.

use super::*;

impl Inferencer<'_> {
    /// Resolve the variant's name independently of the spelled owner's type arguments.
    fn variant_owner(&self, path: &[String], explicit: &[Type]) -> Option<(Type, String)> {
        let name = path.join("::");
        if let Some(variant) = self.declaration_types.variant(&name, &self.module_path) {
            let owner = self.declaration_types.variant_owner_type(
                variant,
                &name,
                explicit,
                &self.module_path,
            );
            let (_, member) = variant.canonical_path.rsplit_once("::")?;
            return Some((owner, member.to_owned()));
        }
        let (variant, owner) = path.split_last()?;
        let ty = if owner == ["Self"] {
            self.lookup("Self")?.ty.clone()
        } else {
            self.declaration_types
                .constructor_type(&owner.join("::"), explicit, &self.module_path)
        };
        let Type::Named { name, .. } = &ty else {
            return None;
        };
        self.types.get(name)?.variants.get(variant)?;
        Some((ty, variant.clone()))
    }

    fn expression_variant(&self, expression: &Expr) -> Option<(Type, String)> {
        match expression {
            Expr::Variable { name, span } if self.variant_references.contains(span) => {
                self.variant_owner(std::slice::from_ref(name), &[])
            }
            Expr::Path { segments, .. } => self.variant_owner(segments, &[]),
            Expr::GenericPath {
                segments,
                arguments,
                ..
            } => self.variant_owner(segments, arguments),
            _ => None,
        }
    }

    pub(super) fn nominal_variant_type(&self, expression: &Expr) -> Option<Type> {
        let (
            Type::Named {
                name,
                mut arguments,
            },
            variant,
        ) = self.expression_variant(expression)?
        else {
            return None;
        };
        let definition = self.types.get(&name)?;
        definition.variants.get(&variant)?;
        if arguments.is_empty() {
            arguments.resize(definition.generic_parameters.len(), Type::Unknown);
        }
        Some(Type::Named { name, arguments })
    }

    pub(super) fn tuple_variant_type(
        &mut self,
        callee: &Expr,
        arguments: &[Expr],
        actual: &[Type],
    ) -> Option<Type> {
        let (
            Type::Named {
                name,
                arguments: type_arguments,
            },
            variant,
        ) = self.expression_variant(callee)?
        else {
            return None;
        };
        let definition = self.types.get(&name)?.clone();
        let VariantDefinition::Tuple(fields) = definition.variants.get(&variant)? else {
            return None;
        };
        let mut substitutions = definition
            .generic_parameters
            .iter()
            .cloned()
            .zip(type_arguments)
            .collect::<HashMap<_, _>>();
        for (field, actual) in fields.iter().zip(actual) {
            infer_type_variables(field, actual, &mut substitutions);
        }
        for (field, argument) in fields.iter().zip(arguments) {
            self.apply_expected_type(argument, &field.substitute(&substitutions));
        }
        Some(Type::Named {
            name,
            arguments: definition
                .generic_parameters
                .iter()
                .map(|parameter| {
                    substitutions
                        .get(parameter)
                        .cloned()
                        .unwrap_or(Type::Unknown)
                })
                .collect(),
        })
    }

    pub(super) fn record_literal(
        &mut self,
        path: &[String],
        fields: &[crate::ast::RecordField],
        returns: &mut Vec<Type>,
    ) -> Type {
        let actual_fields = fields
            .iter()
            .map(|field| (&field.name, self.expression(&field.value, returns)))
            .collect::<Vec<_>>();
        let (owner, variant) = if let Some((owner, name)) = self.variant_owner(path, &[]) {
            (owner, Some(name))
        } else if path == ["Self"] {
            let Some(owner) = self.lookup("Self") else {
                return Type::Unknown;
            };
            (owner.ty.clone(), None)
        } else {
            (
                self.declaration_types
                    .constructor_type(&path.join("::"), &[], &self.module_path),
                None,
            )
        };
        let Type::Named { name, arguments } = owner else {
            return Type::Unknown;
        };
        let Some(definition) = self.types.get(&name).cloned() else {
            return Type::Named { name, arguments };
        };
        let declared_fields = variant
            .as_ref()
            .and_then(|name| definition.variants.get(name))
            .and_then(|variant| match variant {
                VariantDefinition::Record(fields) => Some(fields),
                _ => None,
            })
            .unwrap_or(&definition.fields);
        let mut substitutions = definition
            .generic_parameters
            .iter()
            .cloned()
            .zip(arguments)
            .collect::<HashMap<_, _>>();
        for (field, actual) in actual_fields {
            if let Some(expected) = declared_fields.get(field) {
                infer_type_variables(expected, &actual, &mut substitutions);
            }
        }
        for field in fields {
            if let Some(expected) = declared_fields.get(&field.name) {
                self.apply_expected_type(&field.value, &expected.substitute(&substitutions));
            }
        }
        Type::Named {
            name,
            arguments: definition
                .generic_parameters
                .iter()
                .map(|parameter| {
                    substitutions
                        .get(parameter)
                        .cloned()
                        .unwrap_or(Type::Unknown)
                })
                .collect(),
        }
    }
}
