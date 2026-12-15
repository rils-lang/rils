//! Source function signatures share module and import resolution with types.
use super::*;

#[derive(Clone, Debug)]
pub struct GenericFunctionDeclaration {
    pub parameters: Vec<crate::ast::GenericParameter>,
    pub signature: Type,
    pub(super) inferred_return: Option<Type>,
    pub(super) inferred_parameters: Vec<Option<Type>>,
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
        // Inferred slots are already canonical; never rebind them in the
        // declaring module (e.g. builtin `HashMap` inside a module with its
        // own `struct HashMap`).
        if let Type::Function {
            parameters: Some(parameters),
            return_type,
        } = &mut declaration.signature
        {
            if **return_type == Type::Unknown
                && let Some(inferred) = &declaration.inferred_return
            {
                **return_type = self.resolve_canonical(inferred);
            }
            for (slot, inferred) in parameters.iter_mut().zip(&declaration.inferred_parameters) {
                if *slot == Type::Unknown
                    && let Some(inferred) = inferred
                {
                    *slot = self.resolve_canonical(inferred);
                }
            }
        }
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
                inferred_return: None,
                inferred_parameters: vec![None; parameters.len()],
                module: module.to_vec(),
            });
    }

    pub(crate) fn update_inferred_function_signature(
        &mut self,
        definition: crate::Span,
        signature: &Type,
    ) -> bool {
        let Some(entry) = self.function_definitions.get_mut(&definition) else {
            return false;
        };
        let (
            Type::Function {
                parameters: Some(entry_params),
                return_type: entry_return,
            },
            Type::Function {
                parameters: Some(inferred_params),
                return_type: inferred_return,
            },
        ) = (&entry.signature, signature)
        else {
            return false;
        };
        let mut changed = false;
        if **entry_return == Type::Unknown
            && **inferred_return != Type::Unknown
            && entry.inferred_return.as_ref() != Some(inferred_return.as_ref())
        {
            entry.inferred_return = Some((**inferred_return).clone());
            changed = true;
        }
        if entry_params.len() == inferred_params.len() {
            if entry.inferred_parameters.len() < entry_params.len() {
                entry.inferred_parameters.resize(entry_params.len(), None);
            }
            for ((declared, slot), inferred) in entry_params
                .iter()
                .zip(entry.inferred_parameters.iter_mut())
                .zip(inferred_params)
            {
                if *declared == Type::Unknown
                    && *inferred != Type::Unknown
                    && slot.as_ref() != Some(inferred)
                {
                    *slot = Some(inferred.clone());
                    changed = true;
                }
            }
        }
        changed
    }
}
