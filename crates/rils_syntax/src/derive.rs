use std::collections::HashSet;

use crate::{
    ast::{Program, Stmt},
    parser::ParseError,
    types::Type,
};

/// A derive expander supplied by a trusted language package.
#[derive(Clone, Copy)]
pub struct NativeDeriveDefinition {
    pub name: &'static str,
    /// Traits required of every resolved field by this derive.
    pub field_traits: &'static [&'static str],
    /// Receives the declaration and its unexpanded lexical scope.
    pub expand: fn(&Stmt, &[Stmt]) -> Result<Option<crate::quote::QuotedStatement>, ParseError>,
}

pub(crate) fn expand_with(
    program: &mut Program,
    native_derives: &[NativeDeriveDefinition],
) -> Result<(), ParseError> {
    expand_scope(&mut program.statements, native_derives, &HashSet::new())
}

fn expand_scope(
    statements: &mut Vec<Stmt>,
    native_derives: &[NativeDeriveDefinition],
    inherited_shadowed_traits: &HashSet<String>,
) -> Result<(), ParseError> {
    let mut shadowed_traits = inherited_shadowed_traits.clone();
    let mut has_non_std_glob = false;
    for statement in statements.iter() {
        match statement {
            Stmt::Trait { name, .. } => {
                shadowed_traits.insert(name.clone());
            }
            Stmt::Use { imports, .. } => {
                for import in imports {
                    let is_std_path = matches!(
                        import.path.first().map(String::as_str),
                        Some("core" | "std")
                    );
                    if import.kind == crate::ast::UseImportKind::Glob {
                        if !is_std_path {
                            has_non_std_glob = true;
                        }
                    } else if !is_std_path && let Some(binding) = import.binding_name() {
                        shadowed_traits.insert(binding.to_owned());
                    }
                }
            }
            _ => {}
        }
    }
    for statement in statements.iter() {
        let (name, attributes, span) = match statement {
            Stmt::Struct {
                name,
                attributes,
                span,
                ..
            }
            | Stmt::Enum {
                name,
                attributes,
                span,
                ..
            } => (name, attributes, *span),
            _ => continue,
        };
        for definition in native_derives {
            if attributes
                .iter()
                .any(|attribute| has_derive(attribute, definition.name))
                && statements.iter().any(|candidate| {
                    matches!(candidate, Stmt::Impl {
                        trait_name: Some(trait_name),
                        target: Type::Named { name: target, .. },
                        ..
                    } if target == name
                        && conflicts_with_derived_trait(
                            trait_name,
                            definition.name,
                            &shadowed_traits,
                            has_non_std_glob,
                        ))
                })
            {
                return Err(ParseError {
                    message: format!(
                        "type `{name}` cannot both derive {} and provide an explicit {} impl",
                        definition.name, definition.name
                    ),
                    span,
                });
            }
        }
    }

    let derivatives = statements
        .iter()
        .map(|statement| derive_statements(statement, statements, native_derives))
        .collect::<Result<Vec<_>, _>>()?;
    let mut expanded = Vec::with_capacity(statements.len());
    for (mut statement, derived) in std::mem::take(statements).into_iter().zip(derivatives) {
        if let Stmt::Module {
            statements: Some(module_statements),
            ..
        } = &mut statement
        {
            expand_scope(module_statements, native_derives, &shadowed_traits)?;
        }
        expanded.push(statement);
        expanded.extend(derived);
    }
    *statements = expanded;
    Ok(())
}

fn conflicts_with_derived_trait(
    trait_name: &str,
    derive_name: &str,
    shadowed_traits: &HashSet<String>,
    has_non_std_glob: bool,
) -> bool {
    if trait_leaf(trait_name) != derive_name {
        return false;
    }
    if trait_name.contains("::") {
        trait_name.starts_with("core::") || trait_name.starts_with("std::")
    } else {
        !has_non_std_glob && !shadowed_traits.contains(derive_name)
    }
}

fn derive_statements(
    statement: &Stmt,
    scope: &[Stmt],
    native_derives: &[NativeDeriveDefinition],
) -> Result<Vec<Stmt>, ParseError> {
    if let Stmt::Function { attributes, .. } = statement {
        if let Some(attribute) = attributes.first() {
            return Err(ParseError {
                message: "attributes are not supported on ordinary functions".into(),
                span: attribute.span,
            });
        }
        return Ok(Vec::new());
    }
    let attributes = match statement {
        Stmt::Struct { attributes, .. } | Stmt::Enum { attributes, .. } => attributes,
        _ => return Ok(Vec::new()),
    };
    validate_attributes(attributes, native_derives)?;
    let mut derived = Vec::new();
    for definition in native_derives {
        if attributes
            .iter()
            .any(|attribute| has_derive(attribute, definition.name))
        {
            if let Some(quoted) = (definition.expand)(statement, scope)? {
                let origin = match statement {
                    Stmt::Struct { span, .. } | Stmt::Enum { span, .. } => *span,
                    _ => unreachable!("derive attributes occur on types"),
                };
                derived.push(quoted.parse(origin)?);
            }
        }
    }
    Ok(derived)
}

fn has_derive(attribute: &crate::ast::Attribute, name: &str) -> bool {
    attribute.path == ["derive"]
        && attribute
            .arguments
            .iter()
            .any(|argument| argument.len() == 1 && argument[0] == name)
}

fn trait_leaf(name: &str) -> &str {
    name.rsplit("::").next().unwrap_or(name)
}

fn validate_attributes(
    attributes: &[crate::ast::Attribute],
    native_derives: &[NativeDeriveDefinition],
) -> Result<(), ParseError> {
    let mut seen = HashSet::new();
    for attribute in attributes {
        if attribute.path != ["derive"] {
            return Err(ParseError {
                message: format!("unsupported attribute `{}`", attribute.path.join("::")),
                span: attribute.span,
            });
        }
        for argument in &attribute.arguments {
            let name = argument.join("::");
            if !native_derives
                .iter()
                .any(|definition| definition.name == name)
            {
                return Err(ParseError {
                    message: format!("unsupported derive `{name}`"),
                    span: attribute.span,
                });
            }
            if !seen.insert(name.clone()) {
                return Err(ParseError {
                    message: format!("duplicate `{name}` derive"),
                    span: attribute.span,
                });
            }
        }
    }
    Ok(())
}
