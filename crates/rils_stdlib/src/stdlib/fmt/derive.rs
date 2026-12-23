//! Debug derives belong to the same declaration module as the formatting trait.
use rils_syntax::{
    ast::{Block, Expr, ImplMethod, Parameter, Stmt},
    parser::ParseError,
    quote::QuotedStatement,
    types::Type,
};

fn has_derive(attribute: &rils_syntax::ast::Attribute, name: &str) -> bool {
    attribute.path == ["derive"]
        && attribute
            .arguments
            .iter()
            .any(|argument| argument.len() == 1 && argument[0] == name)
}

pub(super) fn expand(statement: &Stmt) -> Result<Option<QuotedStatement>, ParseError> {
    let (attributes, name, generic_parameters, span) = match statement {
        Stmt::Struct {
            attributes,
            name,
            generic_parameters,
            span,
            ..
        }
        | Stmt::Enum {
            attributes,
            name,
            generic_parameters,
            span,
            ..
        } => (attributes, name, generic_parameters, *span),
        _ => return Ok(None),
    };
    if !attributes
        .iter()
        .any(|attribute| has_derive(attribute, "Debug"))
    {
        return Ok(None);
    }
    let debug_bound = Type::named("core::fmt::Debug");
    let mut impl_generics = generic_parameters.clone();
    for parameter in &mut impl_generics {
        if !parameter.is_const && !parameter.bounds.iter().any(|bound| bound == &debug_bound) {
            parameter.bounds.push(debug_bound.clone());
        }
    }
    let target = Type::Named {
        name: name.clone(),
        arguments: generic_parameters
            .iter()
            .map(|parameter| Type::Variable(parameter.name.clone()))
            .collect(),
    };
    let result_type = Type::Result(
        Box::new(Type::Unit),
        Box::new(Type::named("core::fmt::FormatError")),
    );
    let method = ImplMethod {
        definition_module: None,
        visibility: rils_syntax::ast::Visibility::Private,
        attributes: Vec::new(),
        name: "fmt".into(),
        name_span: span,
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
                    inner: Box::new(Type::named("core::fmt::Formatter")),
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
                        arguments: Vec::new(),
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
        trait_name: Some("core::fmt::Debug".into()),
        target,
        associated_types: Vec::new(),
        methods: vec![method],
        span,
    })))
}
