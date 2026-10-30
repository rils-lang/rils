//! One declaration-driven obligation query for analysis and both backends.
use super::*;
use std::cell::RefCell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TraitObligation {
    Satisfied,
    Unsatisfied,
    Ambiguous,
    Recursive,
}

#[derive(Clone, Debug)]
pub(super) struct ImplementationDeclaration {
    pub target: Type,
    pub trait_type: Type,
    pub parameters: Vec<crate::ast::GenericParameter>,
    pub associated_types: Vec<crate::ast::AssociatedType>,
    pub methods: Vec<String>,
    pub field_traits: Vec<Type>,
    pub module: Vec<String>,
}

type ObligationKey = (Type, Type);

#[derive(Default)]
struct Query {
    active: HashSet<ObligationKey>,
    completed: HashMap<ObligationKey, TraitObligation>,
}

impl DeclarationTypeResolver {
    /// Declaration discovery only; eligibility always goes through the query.
    pub fn declares_trait(&self, owner: &str, trait_name: &str) -> bool {
        let required = self.resolve(&Type::named(trait_name), &[]);
        self.implementations.iter().any(|declaration| {
            matches!(self.resolve(&declaration.target, &declaration.module), Type::Named { name, .. } if name == owner)
                && self.resolve(&declaration.trait_type, &declaration.module) == required
        })
    }
    pub fn implements_trait(&self, target: &Type, trait_name: &str) -> bool {
        self.trait_obligation(target, &Type::named(trait_name)) == TraitObligation::Satisfied
    }

    /// Identify the source implementation selected by a concrete trait obligation.
    /// The returned template retains the impl's generic parameters for lookup in
    /// declaration-owned method tables.
    pub fn trait_implementation_template(&self, target: &Type, required: &Type) -> Option<Type> {
        let target = self.resolve(target, &[]);
        let required = self
            .trait_instance(&target, required)
            .unwrap_or_else(|| self.resolve(required, &[]));
        let mut matches = self.implementations.iter().filter_map(|declaration| {
            self.implementation_bindings(declaration, &target, Some(&required))?;
            let declared = self.resolve(&declaration.trait_type, &declaration.module);
            let declared_target = self.resolve(&declaration.target, &declaration.module);
            Some(
                self.trait_instance(&declared_target, &declared)
                    .unwrap_or(declared),
            )
        });
        let result = matches.next()?;
        matches.next().is_none().then_some(result)
    }

    pub fn copy_fields_eligible(&self, target: &Type) -> bool {
        self.copy_types
            .fields_satisfy(target, |field| self.implements_trait(field, "Copy"))
    }

    /// Trait arguments are part of the identity; they are never erased to a name.
    /// Cache and recursion state belong to a single query, so extending a project
    /// or host declaration table cannot leave stale positive results behind.
    pub fn trait_obligation(&self, target: &Type, required: &Type) -> TraitObligation {
        let required = self
            .trait_instance(target, required)
            .unwrap_or_else(|| self.resolve(required, &[]));
        self.solve(
            &self.resolve(target, &[]),
            &required,
            &RefCell::new(Query::default()),
        )
    }

    pub(super) fn implementation_bindings(
        &self,
        declaration: &ImplementationDeclaration,
        target: &Type,
        required: Option<&Type>,
    ) -> Option<HashMap<String, Type>> {
        let mut bindings = self.match_implementation(declaration, target, required)?;
        let required = self
            .resolve(&declaration.trait_type, &declaration.module)
            .substitute(&bindings);
        let required = self.trait_instance(target, &required).unwrap_or(required);
        if self.trait_obligation(target, &required) != TraitObligation::Satisfied {
            return None;
        }
        bindings.insert("Self".into(), target.clone());
        Some(bindings)
    }

    pub(super) fn match_implementation(
        &self,
        declaration: &ImplementationDeclaration,
        target: &Type,
        required: Option<&Type>,
    ) -> Option<HashMap<String, Type>> {
        let mut bindings = HashMap::new();
        crate::types::infer_generic_arguments(
            &self.resolve(&declaration.target, &declaration.module),
            target,
            &mut bindings,
        )
        .ok()?;
        if let Some(required) = required {
            let declared = self.resolve(&declaration.trait_type, &declaration.module);
            let declared = self.trait_instance(target, &declared).unwrap_or(declared);
            crate::types::infer_generic_arguments(&declared, required, &mut bindings).ok()?;
        }
        Some(bindings)
    }

    fn check_requirements(
        &self,
        declaration: &ImplementationDeclaration,
        target: &Type,
        bindings: &HashMap<String, Type>,
        query: &RefCell<Query>,
    ) -> TraitObligation {
        for parameter in &declaration.parameters {
            let Some(actual) = bindings.get(&parameter.name) else {
                return TraitObligation::Unsatisfied;
            };
            for bound in &parameter.bounds {
                let bound = self
                    .resolve(bound, &declaration.module)
                    .substitute(bindings);
                let result = self.solve(actual, &bound, query);
                if result != TraitObligation::Satisfied {
                    return result;
                }
            }
        }
        if !declaration.field_traits.is_empty() {
            let mut outcome = TraitObligation::Unsatisfied;
            let eligible = self.copy_types.fields_satisfy(target, |field| {
                for bound in &declaration.field_traits {
                    let bound = self.resolve_canonical(bound);
                    outcome = self.solve(field, &bound, query);
                    if outcome != TraitObligation::Satisfied {
                        return false;
                    }
                }
                true
            });
            if !eligible {
                return outcome;
            }
        }
        TraitObligation::Satisfied
    }

    fn solve(&self, target: &Type, required: &Type, query: &RefCell<Query>) -> TraitObligation {
        let normalized = self
            .trait_instance(target, required)
            .unwrap_or_else(|| required.clone());
        let required = &normalized;
        let key = (target.clone(), required.clone());
        {
            let mut state = query.borrow_mut();
            if let Some(result) = state.completed.get(&key) {
                return *result;
            }
            if state.active.len() >= 64 || !state.active.insert(key.clone()) {
                return TraitObligation::Recursive;
            }
        }
        let result = self.solve_uncached(target, required, query);
        let mut state = query.borrow_mut();
        state.active.remove(&key);
        state.completed.insert(key, result);
        result
    }

    fn solve_uncached(
        &self,
        target: &Type,
        required: &Type,
        query: &RefCell<Query>,
    ) -> TraitObligation {
        use TraitObligation::*;
        if let Type::BoundVariable { bounds, .. } = target
            && bounds.iter().any(|bound| {
                self.trait_ancestors(std::slice::from_ref(bound))
                    .iter()
                    .any(|bound| self.trait_instance(target, bound).as_ref() == Some(required))
            })
        {
            return Satisfied;
        }
        let mut matches = 0;
        let mut failure = Unsatisfied;
        for declaration in &self.implementations {
            let Some(bindings) = self.match_implementation(declaration, target, Some(required))
            else {
                continue;
            };
            match self.check_requirements(declaration, target, &bindings, query) {
                Satisfied => matches += 1,
                Unsatisfied => {}
                other => failure = other,
            }
        }
        if matches > 1 {
            return Ambiguous;
        }
        if matches == 1 {
            if matches!(required, Type::Named { name, .. } if crate::standard_library::builtin_trait_name(name) == Some("Copy") && !self.is_declared_type(name))
                && !self.copy_types.fields_satisfy(target, |field| {
                    self.solve(field, required, query) == Satisfied
                })
            {
                return Unsatisfied;
            }
            if let Type::Named { name, .. } = required
                && let Some(declaration) = self.traits.get(name)
            {
                let module = name.rsplit_once("::").map_or_else(Vec::new, |(module, _)| {
                    module.split("::").map(str::to_owned).collect()
                });
                for bound in &declaration.bounds {
                    let result =
                        self.solve(target, &self.resolve(&Type::named(bound), &module), query);
                    if result != Satisfied {
                        return result;
                    }
                }
            } else if let Type::Named { name, .. } = required
                && let Some(declaration) = crate::standard_library::builtin_trait_name(name)
                    .and_then(rils_builtins::builtin)
            {
                for bound in declaration.supertraits {
                    let result = self.solve(target, &Type::named(*bound), query);
                    if result != Satisfied {
                        return result;
                    }
                }
            }
            return Satisfied;
        }
        if failure != Unsatisfied {
            return failure;
        }
        let Type::Named { name, arguments } = required else {
            return Unsatisfied;
        };
        if self.is_declared_type(name) {
            return Unsatisfied;
        }
        if let Some(fields) = rils_builtins::structural_trait_requirements(target, required) {
            return if fields
                .iter()
                .all(|field| self.solve(field, &Type::named(name), query) == Satisfied)
            {
                Satisfied
            } else {
                Unsatisfied
            };
        }
        if !arguments.is_empty() {
            let Some((implementation, bindings)) =
                self.builtin_trait_implementation(target, required)
            else {
                return Unsatisfied;
            };
            return if implementation
                .requirements
                .iter()
                .all(|(parameter, bound)| {
                    bindings.get(parameter).is_some_and(|actual| {
                        self.solve(actual, &Type::named(*bound), query) == Satisfied
                    })
                }) {
                Satisfied
            } else {
                Unsatisfied
            };
        }
        let Some(name) = crate::standard_library::builtin_trait_name(name) else {
            return Unsatisfied;
        };
        let satisfies =
            |ty: &Type, bound: &str| self.solve(ty, &Type::named(bound), query) == Satisfied;
        if rils_builtins::BLANKET_TRAIT_IMPLS
            .iter()
            .any(|&(bound, provided)| provided == name && satisfies(target, bound))
        {
            return Satisfied;
        }
        let supported = if name == "Clone"
            && !matches!(target, Type::Named { name, .. } if self.is_declared_type(name) && !self.host_types.contains(name))
            && satisfies(target, "Copy")
        {
            true
        } else if name == "Copy" {
            match target {
                Type::Named { name, arguments }
                    if self.host_types.contains(name) && arguments.is_empty() =>
                {
                    true
                }
                Type::Named { name, .. } if self.is_declared_type(name) => false,
                Type::Tuple(fields) => fields.iter().all(|field| satisfies(field, "Copy")),
                Type::Array { element, .. } | Type::ArrayParameter { element, .. } => {
                    satisfies(element, "Copy")
                }
                Type::Reference { .. }
                | Type::Function { .. }
                | Type::IntegerVariable(_)
                | Type::IntegerInference(_)
                | Type::FloatVariable(_)
                | Type::FloatInference(_) => true,
                _ => crate::standard_library::builtin_implements_with(target, name, satisfies),
            }
        } else if name == "BitFlags"
            && matches!(target, Type::Named { name, arguments } if arguments.is_empty() && self.host_flags.contains(name))
        {
            true
        } else if matches!(name, "Display" | "Debug") {
            !matches!(target, Type::Named { name, .. } if self.is_declared_type(name) && !self.host_types.contains(name))
                && crate::format_traits::implements(target, name, &|ty, bound| {
                    // The outer nominal query is already active. Only its declared
                    // backend requirements recurse, never the same obligation.
                    if ty == target && bound == name {
                        crate::standard_library::builtin_implements_with(ty, bound, satisfies)
                    } else {
                        satisfies(ty, bound)
                    }
                })
        } else {
            match target {
                Type::Tuple(elements) => {
                    matches!(name, "Default" | "Clone" | "Eq")
                        && elements.iter().all(|ty| satisfies(ty, name))
                }
                Type::Array { .. } if name == "IntoIterator" => true,
                Type::Array { element, length } => {
                    matches!(name, "Default" | "Clone" | "Eq")
                        && (name != "Default" || crate::default::default_plan(target).is_some())
                        && (*length == 0 && name == "Default" || satisfies(element, name))
                }
                Type::Reference { .. } | Type::Function { .. } if name == "Clone" => true,
                Type::Named { name, .. } if self.is_declared_type(name) => false,
                _ => crate::standard_library::builtin_implements_with(target, name, satisfies),
            }
        };
        if supported { Satisfied } else { Unsatisfied }
    }
}
