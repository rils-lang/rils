//! Debug derives belong to the same declaration module as the formatting trait.
use std::collections::HashSet;

use rils_syntax::{
    ast::{Block, EnumVariant, Expr, GenericParameter, ImplMethod, Parameter, Stmt},
    parser::ParseError,
    quote::QuotedStatement,
    source::Span,
    types::Type,
};

fn has_derive(attribute: &rils_syntax::ast::Attribute, name: &str) -> bool {
    attribute.path == ["derive"]
        && attribute
            .arguments
            .iter()
            .any(|argument| argument.len() == 1 && argument[0] == name)
}

fn declared_types(scope: &[Stmt]) -> (HashSet<String>, HashSet<String>) {
    let mut debug_types = HashSet::new();
    let mut nominal_types = HashSet::new();
    for statement in scope {
        match statement {
            Stmt::Struct {
                name, attributes, ..
            }
            | Stmt::Enum {
                name, attributes, ..
            } => {
                nominal_types.insert(name.clone());
                if attributes
                    .iter()
                    .any(|attribute| has_derive(attribute, "Debug"))
                {
                    debug_types.insert(name.clone());
                }
            }
            Stmt::Impl {
                trait_name: Some(trait_name),
                target: Type::Named { name, .. },
                ..
            } if trait_name.rsplit("::").next() == Some("Debug") => {
                debug_types.insert(name.clone());
            }
            _ => {}
        }
    }
    (debug_types, nominal_types)
}

pub(super) fn expand(
    statement: &Stmt,
    scope: &[Stmt],
) -> Result<Option<QuotedStatement>, ParseError> {
    let (debug_types, nominal_types) = declared_types(scope);
    let (attributes, name, name_span, generic_parameters, field_types, span) = match statement {
        Stmt::Struct {
            attributes,
            name,
            name_span,
            generic_parameters,
            fields,
            span,
            ..
        } => (
            attributes,
            name,
            name_span,
            generic_parameters,
            fields
                .iter()
                .map(|field| (&field.type_annotation, field.span))
                .collect::<Vec<_>>(),
            *span,
        ),
        Stmt::Enum {
            attributes,
            name,
            name_span,
            generic_parameters,
            variants,
            span,
            ..
        } => {
            let mut types = Vec::new();
            for variant in variants {
                match variant {
                    EnumVariant::Unit { .. } => {}
                    EnumVariant::Tuple { fields, span, .. } => {
                        types.extend(fields.iter().map(|ty| (ty, *span)))
                    }
                    EnumVariant::Record { fields, .. } => types.extend(
                        fields
                            .iter()
                            .map(|field| (&field.type_annotation, field.span)),
                    ),
                }
            }
            (
                attributes,
                name,
                name_span,
                generic_parameters,
                types,
                *span,
            )
        }
        _ => return Ok(None),
    };
    if !attributes
        .iter()
        .any(|attribute| has_derive(attribute, "Debug"))
    {
        return Ok(None);
    }
    let mut impl_generics = generic_parameters.clone();
    for (ty, field_span) in field_types {
        require_debug(
            ty,
            &mut impl_generics,
            &debug_types,
            &nominal_types,
            name,
            field_span,
        )?;
    }
    let target = Type::Named {
        name: name.clone(),
        arguments: generic_parameters
            .iter()
            .map(|parameter| Type::Variable(parameter.name.clone()))
            .collect(),
    };
    let result_type = Type::Result(Box::new(Type::Unit), Box::new(Type::named("FormatError")));
    let method = ImplMethod {
        definition_module: None,
        attributes: Vec::new(),
        name: "fmt".into(),
        name_span: *name_span,
        generic_parameters: Vec::new(),
        parameters: vec![
            Parameter {
                name: "self".into(),
                mutable: false,
                type_annotation: Some(Type::Reference {
                    mutable: false,
                    inner: Box::new(target.clone()),
                }),
                span,
            },
            Parameter {
                name: "formatter".into(),
                mutable: true,
                type_annotation: Some(Type::Reference {
                    mutable: true,
                    inner: Box::new(Type::named("Formatter")),
                }),
                span,
            },
        ],
        return_type: Some(result_type),
        body: Block {
            statements: vec![Stmt::Expr {
                expression: Expr::Call {
                    callee: Box::new(Expr::Member {
                        object: Box::new(Expr::Variable {
                            name: "formatter".into(),
                            span,
                        }),
                        name: "write_derived_debug".into(),
                        span,
                    }),
                    arguments: vec![Expr::Variable {
                        name: "self".into(),
                        span,
                    }],
                    span,
                },
                terminated: false,
            }],
            span,
        },
        span,
    };
    Ok(Some(QuotedStatement::from_statement(Stmt::Impl {
        trait_arguments: Vec::new(),
        generic_parameters: impl_generics,
        trait_name: Some("Debug".into()),
        target,
        associated_types: Vec::new(),
        methods: vec![method],
        span,
    })))
}

fn require_debug(
    ty: &Type,
    generics: &mut [GenericParameter],
    debug_types: &HashSet<String>,
    nominal_types: &HashSet<String>,
    owner: &str,
    span: Span,
) -> Result<(), ParseError> {
    let supported = match ty {
        Type::Function { .. } => false,
        Type::Variable(name) => generics
            .iter_mut()
            .find(|parameter| parameter.name == *name)
            .is_some_and(|parameter| {
                if !parameter
                    .bounds
                    .iter()
                    .any(|bound| bound == &Type::named("Debug"))
                {
                    parameter.bounds.push(Type::named("Debug"));
                }
                true
            }),
        Type::Tuple(elements) => elements
            .iter()
            .all(|ty| require_debug(ty, generics, debug_types, nominal_types, owner, span).is_ok()),
        Type::Array { element, .. }
        | Type::Option(element)
        | Type::Reference { inner: element, .. } => {
            require_debug(element, generics, debug_types, nominal_types, owner, span).is_ok()
        }
        Type::Result(ok, error) => {
            require_debug(ok, generics, debug_types, nominal_types, owner, span).is_ok()
                && require_debug(error, generics, debug_types, nominal_types, owner, span).is_ok()
        }
        Type::Named { name, arguments } => {
            (!nominal_types.contains(name) || debug_types.contains(name))
                && arguments.iter().all(|ty| {
                    require_debug(ty, generics, debug_types, nominal_types, owner, span).is_ok()
                })
        }
        _ => true,
    };
    if supported {
        Ok(())
    } else {
        Err(ParseError {
            message: format!(
                "cannot derive Debug for `{owner}`: field type `{ty}` does not implement Debug"
            ),
            span,
        })
    }
}
