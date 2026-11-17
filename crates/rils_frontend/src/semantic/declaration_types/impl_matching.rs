//! Directional implementation matching, without call-site coercions or inference.
use super::{HashMap, Type, bound_identity};
use crate::ast::GenericParameter;

pub(super) struct ImplMatcher<'a> {
    parameters: &'a [GenericParameter],
    pub bindings: HashMap<String, Type>,
}

impl<'a> ImplMatcher<'a> {
    pub fn new(parameters: &'a [GenericParameter]) -> Self {
        Self {
            parameters,
            bindings: HashMap::new(),
        }
    }

    fn parameter(&self, name: &str, is_const: bool) -> bool {
        self.parameters
            .iter()
            .any(|parameter| parameter.name == name && parameter.is_const == is_const)
    }

    fn bind(&mut self, name: &str, actual: &Type) -> bool {
        if matches!(actual, Type::Unknown) {
            return false;
        }
        if let Some(previous) = self.bindings.get(name) {
            // Values here are in the caller's scope, even when their names also
            // occur in the impl. Never infer or substitute them a second time.
            return bound_identity::same(previous, actual);
        }
        self.bindings.insert(name.into(), actual.clone());
        true
    }

    fn list(&mut self, patterns: &[Type], actuals: &[Type]) -> bool {
        patterns.len() == actuals.len()
            && patterns
                .iter()
                .zip(actuals)
                .all(|(pattern, actual)| self.matches(pattern, actual))
    }

    /// Call-site conversions are deliberately separate from impl identity.
    pub fn argument_matches(&mut self, expected: &Type, actual: &Type) -> bool {
        match (expected, actual) {
            (
                Type::Reference { mutable, inner },
                Type::Reference {
                    mutable: actual_mutable,
                    inner: actual,
                },
            ) => (!mutable || *actual_mutable) && self.argument_matches(inner, actual),
            (
                Type::Slice(element),
                Type::Array {
                    element: actual, ..
                },
            ) => self.matches(element, actual),
            _ => self.matches(expected, actual),
        }
    }

    pub fn matches(&mut self, pattern: &Type, actual: &Type) -> bool {
        match (pattern, actual) {
            (Type::Variable(name) | Type::BoundVariable { name, .. }, actual)
                if self.parameter(name, false) =>
            {
                self.bind(name, actual)
            }
            (
                Type::ArrayParameter { element, length },
                Type::Array {
                    element: actual,
                    length: count,
                },
            ) if self.parameter(length, true) => {
                self.bind(length, &Type::ConstUsize(*count)) && self.matches(element, actual)
            }
            (
                Type::ArrayParameter { element, length },
                Type::ArrayParameter {
                    element: actual,
                    length: count,
                },
            ) => {
                let same_length = if self.parameter(length, true) {
                    self.bind(length, &Type::Variable(count.clone()))
                } else {
                    length == count
                };
                same_length && self.matches(element, actual)
            }
            (
                Type::Array { element, length },
                Type::Array {
                    element: actual,
                    length: count,
                },
            ) => length == count && self.matches(element, actual),
            (Type::Option(pattern), Type::Option(actual))
            | (Type::Slice(pattern), Type::Slice(actual)) => self.matches(pattern, actual),
            (
                Type::Reference { mutable, inner },
                Type::Reference {
                    mutable: actual_mutable,
                    inner: actual,
                },
            ) => mutable == actual_mutable && self.matches(inner, actual),
            (Type::Result(ok, err), Type::Result(actual_ok, actual_err)) => {
                self.matches(ok, actual_ok) && self.matches(err, actual_err)
            }
            (Type::Tuple(pattern), Type::Tuple(actual)) => self.list(pattern, actual),
            (
                Type::Named { name, arguments },
                Type::Named {
                    name: actual_name,
                    arguments: actual,
                },
            ) => name == actual_name && self.list(arguments, actual),
            (
                Type::Function {
                    parameters,
                    return_type,
                },
                Type::Function {
                    parameters: actual_parameters,
                    return_type: actual_return,
                },
            ) => {
                let parameters_match = match (parameters, actual_parameters) {
                    (Some(pattern), Some(actual)) => self.list(pattern, actual),
                    (None, None) => true,
                    _ => false,
                };
                parameters_match && self.matches(return_type, actual_return)
            }
            (
                Type::Associated {
                    base,
                    trait_name,
                    trait_arguments,
                    name,
                    arguments,
                },
                Type::Associated {
                    base: actual_base,
                    trait_name: actual_trait,
                    trait_arguments: actual_trait_arguments,
                    name: actual_name,
                    arguments: actual_arguments,
                },
            ) => {
                trait_name == actual_trait
                    && name == actual_name
                    && self.matches(base, actual_base)
                    && self.list(trait_arguments, actual_trait_arguments)
                    && self.list(arguments, actual_arguments)
            }
            (Type::Unknown, _) | (_, Type::Unknown) => false,
            _ => bound_identity::same(pattern, actual),
        }
    }
}
