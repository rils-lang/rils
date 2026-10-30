//! Generate fieldwise PartialEq implementations from source declarations.
use rils_syntax::{
    ast::{EnumVariant, Stmt},
    parser::ParseError,
    quote::QuotedStatement,
};

pub(super) fn expand(statement: &Stmt) -> Result<Option<QuotedStatement>, ParseError> {
    let (name, parameters, body) = match statement {
        Stmt::Struct {
            name,
            generic_parameters,
            fields,
            ..
        } => {
            let comparisons = fields
                .iter()
                .map(|field| format!("self.{0} == other.{0}", field.name))
                .collect::<Vec<_>>();
            (name, generic_parameters, conjunction(&comparisons))
        }
        Stmt::Enum {
            name,
            generic_parameters,
            variants,
            ..
        } => {
            let arms = variants
                .iter()
                .map(|variant| variant_arm(name, variant))
                .collect::<Vec<_>>();
            (
                name,
                generic_parameters,
                format!("match self {{ {} }}", arms.join(", ")),
            )
        }
        _ => return Ok(None),
    };
    let (impl_generics, type_arguments) =
        super::super::traits::derive::generics(parameters, "core::cmp::PartialEq");
    Ok(Some(QuotedStatement::new(format!(
        "impl {impl_generics} core::cmp::PartialEq for {name}{type_arguments} {{ fn eq(&self, other: &Self) -> bool {{ {body} }} }}"
    ))))
}

fn conjunction(comparisons: &[String]) -> String {
    if comparisons.is_empty() {
        "true".into()
    } else {
        comparisons.join(" && ")
    }
}

fn variant_arm(owner: &str, variant: &EnumVariant) -> String {
    let (name, left, right, comparisons) = match variant {
        EnumVariant::Unit { name, .. } => (name, String::new(), String::new(), Vec::new()),
        EnumVariant::Tuple { name, fields, .. } => {
            let left = (0..fields.len())
                .map(|index| format!("__left_{index}"))
                .collect::<Vec<_>>();
            let right = (0..fields.len())
                .map(|index| format!("__right_{index}"))
                .collect::<Vec<_>>();
            let comparisons = left
                .iter()
                .zip(&right)
                .map(|(left, right)| format!("*{left} == *{right}"))
                .collect();
            (
                name,
                format!("({})", left.join(", ")),
                format!("({})", right.join(", ")),
                comparisons,
            )
        }
        EnumVariant::Record { name, fields, .. } => {
            let left = fields
                .iter()
                .enumerate()
                .map(|(index, field)| format!("{}: __left_{index}", field.name))
                .collect::<Vec<_>>();
            let right = fields
                .iter()
                .enumerate()
                .map(|(index, field)| format!("{}: __right_{index}", field.name))
                .collect::<Vec<_>>();
            let comparisons = (0..fields.len())
                .map(|index| format!("*__left_{index} == *__right_{index}"))
                .collect();
            (
                name,
                format!("{{ {} }}", left.join(", ")),
                format!("{{ {} }}", right.join(", ")),
                comparisons,
            )
        }
    };
    let result = conjunction(&comparisons);
    format!(
        "{owner}::{name}{left} => match other {{ {owner}::{name}{right} => {result}, _ => false }}"
    )
}
