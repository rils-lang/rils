//! Trait queries over canonical source declarations and the shared builtin table.
use super::*;

#[derive(Clone, Debug)]
pub(super) struct TraitDeclaration {
    pub parameters: Vec<crate::ast::GenericParameter>,
    pub methods: Vec<crate::ast::TraitMethod>,
    pub associated_types: Vec<crate::ast::AssociatedType>,
    pub bounds: Vec<String>,
}

impl DeclarationTypeResolver {
    pub fn trait_member(&self, trait_name: &str, target: &Type, member: &str) -> Option<Type> {
        self.trait_member_type(&Type::named(trait_name), target, member)
    }

    pub fn trait_member_type(&self, required: &Type, target: &Type, member: &str) -> Option<Type> {
        let Type::Named {
            name: trait_name,
            arguments,
        } = required
        else {
            return None;
        };
        if let Some(declaration) = self.traits.get(trait_name) {
            if declaration.parameters.len() != arguments.len() {
                return None;
            }
            let method = declaration
                .methods
                .iter()
                .find(|method| method.name == member)?;
            let module = trait_name
                .split("::")
                .map(str::to_owned)
                .collect::<Vec<_>>();
            let module = &module[..module.len() - 1];
            let mut bindings = HashMap::from([("Self".into(), target.clone())]);
            bindings.extend(
                declaration
                    .parameters
                    .iter()
                    .map(|p| p.name.clone())
                    .zip(arguments.iter().cloned()),
            );
            return Some(Type::function(
                method
                    .parameters
                    .iter()
                    .map(|parameter| {
                        let ty = parameter.type_annotation.clone().unwrap_or_else(|| {
                            if parameter.name == "self" {
                                Type::Variable("Self".into())
                            } else {
                                Type::Unknown
                            }
                        });
                        crate::trait_defaults::resolve_associated_type(
                            self.resolve(
                                &self.qualify_projections(
                                    &ty,
                                    &HashMap::from([("Self".to_owned(), vec![required.clone()])]),
                                    module,
                                ),
                                module,
                            ),
                            target,
                            trait_name,
                            &[],
                        )
                        .substitute(&bindings)
                    })
                    .collect(),
                crate::trait_defaults::resolve_associated_type(
                    self.resolve(
                        &self.qualify_projections(
                            method.return_type.as_ref().unwrap_or(&Type::Unit),
                            &HashMap::from([("Self".to_owned(), vec![required.clone()])]),
                            module,
                        ),
                        module,
                    ),
                    target,
                    trait_name,
                    &[],
                )
                .substitute(&bindings),
            ));
        }
        crate::standard_library::builtin_trait_member_type(trait_name, target, member)
    }
}
