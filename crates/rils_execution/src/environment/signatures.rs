//! Read registered host signatures without materializing runtime payloads.
use super::*;
use crate::FunctionSignature;
use std::collections::HashSet;

impl Environment {
    pub fn local_binding_types(&self) -> impl Iterator<Item = (&str, Type)> {
        self.values.iter().filter_map(|(name, slot)| {
            let slot = slot.borrow();
            let ty = slot
                .type_annotation
                .clone()
                .or_else(|| Type::of_value(slot.value.as_ref()?))?;
            Some((name.as_str(), ty))
        })
    }

    pub fn host_function_signatures(&self) -> HashMap<String, FunctionSignature> {
        fn collect(
            environment: &Environment,
            prefix: &str,
            active: &mut HashSet<usize>,
            signatures: &mut HashMap<String, FunctionSignature>,
        ) {
            for (name, slot) in &environment.values {
                let slot = slot.borrow();
                let path = if prefix.is_empty() {
                    name.clone()
                } else {
                    format!("{prefix}::{name}")
                };
                let Some(value) = slot.value.as_ref() else {
                    continue;
                };
                let signature = if let Some(function) =
                    value.as_callable::<crate::value::HostFunction>()
                {
                    function.declared_signature()
                } else if let Some(function) = value.as_callable::<crate::value::NativeFunction>() {
                    function.declared_signature()
                } else {
                    continue;
                };
                signatures.insert(path, signature);
            }
            for (name, declaration) in &environment.names {
                if let Declaration::Module(module) = declaration {
                    let identity = Rc::as_ptr(module) as usize;
                    if active.insert(identity) {
                        let path = if prefix.is_empty() {
                            name.clone()
                        } else {
                            format!("{prefix}::{name}")
                        };
                        collect(&module.members.borrow(), &path, active, signatures);
                        active.remove(&identity);
                    }
                }
            }
        }
        let mut signatures = HashMap::new();
        collect(self, "", &mut HashSet::new(), &mut signatures);
        for owner in self.visible_host_definitions() {
            for (name, method) in owner.methods.borrow().iter() {
                let mut signature = method.declared_signature();
                if let Some(parameters) = &mut signature.parameters {
                    parameters.insert(0, Type::named(&owner.name));
                }
                signatures.insert(format!("{}::{name}", owner.name), signature);
            }
        }
        signatures
    }
}
