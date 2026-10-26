//! Lexical generic assumptions are retained independently of concrete bindings.
use super::*;

impl Environment {
    pub fn set_generic_bounds(&mut self, parameters: &[crate::ast::GenericParameter]) {
        self.type_bounds.extend(
            parameters
                .iter()
                .map(|parameter| (parameter.name.clone(), parameter.bounds.clone())),
        );
    }

    fn type_bounds(&self) -> HashMap<String, Vec<Type>> {
        let mut bounds = self
            .parent
            .as_ref()
            .map(|parent| parent.borrow().type_bounds())
            .unwrap_or_default();
        bounds.extend(self.type_bounds.clone());
        bounds
    }

    pub fn qualify_type_projections(&self, ty: &Type) -> Type {
        self.declarations
            .qualify_projections(ty, &self.type_bounds(), &self.module_path)
    }

    pub fn generic_member_candidates(&self, target: &Type, member: &str) -> Vec<(Type, Type)> {
        let bounds = match target {
            Type::BoundVariable { bounds, .. } => bounds.clone(),
            Type::Variable(name) => self.type_bounds().remove(name).unwrap_or_default(),
            _ => return Vec::new(),
        };
        let bindings = self.type_bindings();
        let bounds = bounds
            .iter()
            .map(|bound| self.resolve_declaration_type(bound).substitute(&bindings))
            .collect::<Vec<_>>();
        self.declaration_types().bound_member_candidates(
            &bounds,
            &self.resolve_declaration_type(&target.substitute(&bindings)),
            member,
        )
    }
}
