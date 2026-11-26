//! Match nominal values against declarations in the running image.
use super::*;
use crate::ast::{EnumVariant, NamedField};
use rils_execution::patterns::{Nominal, PatternContext};

impl PatternContext for BytecodeModule {
    type Owner = usize;
    type Literal = HirLiteral;

    fn owner_matches(&self, expected: &usize, actual: Nominal<'_>) -> Result<bool, String> {
        // A value returned by another image has that image's declaration identities.
        let (name, compatible) = match (self.types.get(*expected), actual) {
            (Some(RuntimeType::Struct(decl)), Nominal::Struct(actual))
                if decl.name == actual.name =>
            {
                (
                    &decl.name,
                    Rc::ptr_eq(decl, actual) || same_fields(&decl.fields, &actual.fields),
                )
            }
            (Some(RuntimeType::Enum(decl)), Nominal::Enum(actual))
                if decl.name == actual.definition.name =>
            {
                (
                    &decl.name,
                    Rc::ptr_eq(decl, &actual.definition)
                        || decl
                            .variants
                            .get(actual.index)
                            .is_some_and(|expected| same_variant(expected, actual.declaration())),
                )
            }
            _ => return Ok(false),
        };
        if !compatible {
            return Err(format!(
                "record pattern does not match the declaration of {name} in the supplying image"
            ));
        }
        Ok(true)
    }

    fn literal_value(&self, literal: &HirLiteral) -> Result<Value, String> {
        Ok(rils_execution::constant_data::scalar_value(literal))
    }
}

fn same_fields(left: &[NamedField], right: &[NamedField]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .all(|(a, b)| a.name == b.name && a.type_annotation == b.type_annotation)
}

fn same_variant(expected: &EnumVariant, actual: &EnumVariant) -> bool {
    use EnumVariant::*;
    match (expected, actual) {
        (Unit { name: a, .. }, Unit { name: b, .. }) => a == b,
        (
            Tuple {
                name: a,
                fields: left,
                ..
            },
            Tuple {
                name: b,
                fields: right,
                ..
            },
        ) => a == b && left == right,
        (
            Record {
                name: a,
                fields: left,
                ..
            },
            Record {
                name: b,
                fields: right,
                ..
            },
        ) => a == b && same_fields(left, right),
        _ => false,
    }
}

impl VirtualMachine<'_> {
    pub(super) fn match_pattern(
        &self,
        pattern: &HirPattern,
        source: usize,
        bind: bool,
        span: Span,
    ) -> Result<bool, BytecodeError> {
        let value = self.frame().registers[source]
            .as_ref()
            .ok_or_else(|| BytecodeError::new("match value register is empty", span))?;
        if !bind {
            return rils_execution::patterns::matches(self.module, pattern, value)
                .map_err(|message| BytecodeError::new(message, span));
        }
        let mut bindings = Vec::new();
        let matched =
            rils_execution::patterns::match_and_bind(self.module, pattern, value, &mut bindings)
                .map_err(|message| BytecodeError::new(message, span))?;
        for (local, value) in bindings {
            self.frame().locals[local].borrow_mut().initialize(value);
        }
        Ok(matched)
    }
}
