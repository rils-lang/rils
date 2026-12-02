//! Bind nominal layouts once per concrete instance in this VM.
use super::*;

impl VirtualMachine<'_> {
    pub(super) fn construct(
        &mut self,
        type_id: usize,
        mut arguments: Vec<Type>,
        variant: Option<usize>,
        fields: &[usize],
        span: Span,
    ) -> Result<Value, BytecodeError> {
        let bindings = &self.frame().type_bindings;
        if !bindings.is_empty() {
            for ty in &mut arguments {
                *ty = ty.substitute(bindings);
            }
        }
        let values = self.take_registers(fields, span)?;
        let entry = self.state.constructors.entry((type_id, arguments, variant));
        let plan = match entry {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => {
                let name = match &self.module.types[type_id] {
                    RuntimeType::Struct(def) => &def.name,
                    RuntimeType::Enum(def) => &def.name,
                };
                let ty = Type::Named {
                    name: name.clone(),
                    arguments: e.key().1.clone(),
                };
                e.insert(
                    self.native_context
                        .storage()
                        .bind_constructor(&ty, variant)
                        .map_err(|message| BytecodeError::new(message, span))?,
                )
            }
        };
        plan.construct(values)
            .map_err(|message| BytecodeError::new(message, span))
    }
}
