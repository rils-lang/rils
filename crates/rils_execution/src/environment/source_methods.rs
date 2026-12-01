//! Source method bodies share declaration identities across all Self types.
use super::*;
use crate::value::UserFunction;

impl Environment {
    pub fn register_source_method(
        &self,
        location: rils_frontend::semantic::SourceMethodId,
        function: Rc<UserFunction>,
    ) {
        self.declarations
            .source_methods
            .borrow_mut()
            .insert(location, function);
    }

    pub fn source_trait_method(
        &self,
        target: &Type,
        required: &Type,
        member: &str,
    ) -> Option<Rc<UserFunction>> {
        let location = self
            .declaration_types()
            .source_trait_method(target, required, member)?;
        self.declarations
            .source_methods
            .borrow()
            .get(&location)
            .cloned()
    }
}
