//! Directional implementation matching, without call-site coercions or inference.
use super::{HashMap, Type, bound_identity};
use crate::ast::GenericParameter;

/// Parameters on the right belong to the caller and must keep their identity,
/// even when several occurrences constrain the same omitted owner parameter.
pub(crate) fn associated_signature_bindings(
    template: &Type,
    actual: &Type,
) -> Option<HashMap<String, Type>> {
    let Type::Function {
        parameters: Some(formal),
        return_type,
    } = template
    else {
        return None;
    };
    let Type::Function {
        parameters: Some(arguments),
        return_type: result,
    } = actual
    else {
        return None;
    };
    let mut matcher = ImplMatcher {
        parameters: None,
        bindings: HashMap::new(),
    };
    if formal.len() != arguments.len()
        || !formal
            .iter()
            .zip(arguments)
            .all(|(expected, actual)| matcher.argument_matches(expected, actual))
    {
        return None;
    }
    if result.is_type_witness() && !matcher.matches(return_type, result) {
        return None;
    }
    Some(matcher.bindings)
}

pub(crate) struct ImplMatcher<'a> {
    // A standalone declaration signature binds its own variables. An impl
    // pattern binds only parameters declared on that impl.
    parameters: Option<&'a [GenericParameter]>,
    pub bindings: HashMap<String, Type>,
}

impl<'a> ImplMatcher<'a> {
    pub fn new(parameters: &'a [GenericParameter]) -> Self {
        Self {
            parameters: Some(parameters),
            bindings: HashMap::new(),
        }
    }

    fn parameter(&self, name: &str, is_const: bool) -> bool {
        self.parameters.is_none_or(|parameters| {
            parameters
                .iter()
                .any(|parameter| parameter.name == name && parameter.is_const == is_const)
        })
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
                }
                | Type::ArrayParameter {
                    element: actual, ..
                },
            ) => self.argument_matches(element, actual),
            (Type::Slice(element), Type::Named { name, arguments })
                if name == "Vec" && arguments.len() == 1 =>
            {
                self.argument_matches(element, &arguments[0])
            }
            (Type::Str, actual) if rils_syntax::types::is_str_coercible_owner(actual) => true,
            (Type::Integer(_), Type::IntegerInference(_) | Type::IntegerVariable(_)) => true,
            (Type::Float(_), Type::FloatInference(_) | Type::FloatVariable(_)) => true,
            (
                Type::Array { element, length },
                Type::Array {
                    element: actual,
                    length: count,
                },
            ) => length == count && self.argument_matches(element, actual),
            (
                Type::ArrayParameter { element, length },
                Type::Array {
                    element: actual,
                    length: count,
                },
            ) if self.parameter(length, true) => {
                self.bind(length, &Type::ConstUsize(*count))
                    && self.argument_matches(element, actual)
            }
            (Type::Tuple(pattern), Type::Tuple(actual)) => {
                pattern.len() == actual.len()
                    && pattern
                        .iter()
                        .zip(actual)
                        .all(|(p, a)| self.argument_matches(p, a))
            }
            (Type::Option(pattern), Type::Option(actual))
            | (Type::Slice(pattern), Type::Slice(actual)) => self.argument_matches(pattern, actual),
            (Type::Result(ok, err), Type::Result(actual_ok, actual_err)) => {
                self.argument_matches(ok, actual_ok) && self.argument_matches(err, actual_err)
            }
            (
                Type::Named { name, arguments },
                Type::Named {
                    name: actual_name,
                    arguments: actual,
                },
            ) => {
                name == actual_name
                    && arguments.len() == actual.len()
                    && arguments
                        .iter()
                        .zip(actual)
                        .all(|(p, a)| self.argument_matches(p, a))
            }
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
                Type::ConstrainedTrait {
                    name,
                    arguments,
                    bindings,
                },
                Type::ConstrainedTrait {
                    name: actual_name,
                    arguments: actual,
                    bindings: actual_bindings,
                },
            ) => {
                name == actual_name
                    && self.list(arguments, actual)
                    && bindings.len() == actual_bindings.len()
                    && bindings
                        .iter()
                        .zip(actual_bindings)
                        .all(|((k1, v1), (k2, v2))| k1 == k2 && self.matches(v1, v2))
            }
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
