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
        let mut declaration = self.functions.get(&path)?.clone();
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
}
