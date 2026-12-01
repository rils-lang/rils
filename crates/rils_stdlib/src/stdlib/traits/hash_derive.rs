//! Fieldwise hash implementations generated from standard-library declarations.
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
            let body = fields
                .iter()
                .map(|field| {
                    format!(
                        "<{} as core::hash::Hash>::hash(&self.{}, state);",
                        field.type_annotation, field.name
                    )
                })
                .collect::<String>();
            (name, generic_parameters, body)
        }
        Stmt::Enum {
            name,
            generic_parameters,
            variants,
            ..
        } => {
            let arms = variants
                .iter()
                .enumerate()
                .map(|(index, variant)| arm(name, index, variant))
                .collect::<Vec<_>>();
            (
                name,
                generic_parameters,
                format!("match self {{ {} }}", arms.join(", ")),
            )
        }
        _ => return Ok(None),
    };
    let (impl_generics, type_arguments) = super::derive::generics(parameters, "core::hash::Hash");
    let mut hasher = "__RilsHasher".to_owned();
    while parameters.iter().any(|parameter| parameter.name == hasher) {
        hasher.push('_');
    }
    let source = format!(
        "impl {impl_generics} core::hash::Hash for {name}{type_arguments} {{ fn hash<{hasher}: core::hash::Hasher>(&self, state: &mut {hasher}) {{ {body} }} }}"
    );
    Ok(Some(QuotedStatement::new(source)))
}

fn arm(owner: &str, index: usize, variant: &EnumVariant) -> String {
    let (name, pattern, hashes) = match variant {
        EnumVariant::Unit { name, .. } => (name, String::new(), Vec::new()),
        EnumVariant::Tuple { name, fields, .. } => {
            let bindings = (0..fields.len())
                .map(|index| format!("__rils_field_{index}"))
                .collect::<Vec<_>>();
            let hashes = fields
                .iter()
                .zip(&bindings)
                .map(|(ty, binding)| format!("<{ty} as core::hash::Hash>::hash({binding}, state);"))
                .collect();
            (name, format!("({})", bindings.join(", ")), hashes)
        }
        EnumVariant::Record { name, fields, .. } => {
            let bindings = fields
                .iter()
                .enumerate()
                .map(|(index, field)| format!("{}: __rils_field_{index}", field.name))
                .collect::<Vec<_>>();
            let hashes = fields
                .iter()
                .enumerate()
                .map(|(index, field)| {
                    format!(
                        "<{} as core::hash::Hash>::hash(__rils_field_{index}, state);",
                        field.type_annotation
                    )
                })
                .collect();
            (name, format!("{{ {} }}", bindings.join(", ")), hashes)
        }
    };
    format!(
        "{owner}::{name}{pattern} => {{ let __rils_variant_tag = {index}usize; <usize as core::hash::Hash>::hash(&__rils_variant_tag, state); {} }}",
        hashes.join(" ")
    )
}
