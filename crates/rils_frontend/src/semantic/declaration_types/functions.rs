//! Source function signatures share module and import resolution with types.
use super::*;

#[derive(Clone, Debug)]
pub struct GenericFunctionDeclaration {
    pub parameters: Vec<crate::ast::GenericParameter>,
    pub signature: Type,
    pub(super) module: Vec<String>,
}

impl DeclarationTypeResolver {
    pub fn function_path(&self, name: &str, module: &[String]) -> Option<String> {
        self.declaration_path(
            name,
            module,
            &mut HashSet::new(),
            DeclarationNamespace::Function,
        )
    }

    pub fn function(&self, name: &str, module: &[String]) -> Option<GenericFunctionDeclaration> {
        let path = self.function_path(name, module)?;
        self.function_by_definition(*self.functions.get(&path)?)
    }

    /// Look up the declaration selected by lexical name resolution, including
    /// local functions that must never enter the module-level path namespace.
    pub(crate) fn function_by_definition(
        &self,
        definition: crate::Span,
    ) -> Option<GenericFunctionDeclaration> {
        let mut declaration = self.function_definitions.get(&definition)?.clone();
        let bounds = declaration
            .parameters
            .iter()
            .map(|parameter| (parameter.name.clone(), parameter.bounds.clone()))
            .collect();
        declaration.signature = self.resolve(
            &self.qualify_projections(&declaration.signature, &bounds, &declaration.module),
            &declaration.module,
        );
        for parameter in &mut declaration.parameters {
            parameter.bounds = parameter
                .bounds
                .iter()
                .map(|bound| self.resolve(bound, &declaration.module))
                .collect();
        }
        Some(declaration)
    }

    pub(crate) fn collect_function_definition(&mut self, statement: &Stmt, module: &[String]) {
        let Stmt::Function {
            name_span,
            generic_parameters,
            parameters,
            return_type,
            ..
        } = statement
        else {
            return;
        };
        self.function_definitions
            .entry(*name_span)
            .or_insert_with(|| GenericFunctionDeclaration {
                parameters: generic_parameters.clone(),
                signature: Type::function(
                    parameters
                        .iter()
                        .map(|parameter| parameter.type_annotation.clone().unwrap_or(Type::Unknown))
                        .collect(),
                    return_type.clone().unwrap_or(Type::Unknown),
                ),
                module: module.to_vec(),
            });
    }
}
