use super::*;
use rils_execution::patterns::{Nominal, PatternContext};
use rils_frontend::semantic::NominalOwner;

pub(super) struct PatternDeclarations<'a>(pub &'a EnvironmentRef);

impl PatternContext for PatternDeclarations<'_> {
    type Owner = NominalOwner;
    type Literal = Literal;

    fn owner_matches(&self, expected: &NominalOwner, actual: Nominal<'_>) -> Result<bool, String> {
        let declaration = self
            .0
            .borrow()
            .canonical_declaration(expected.name())
            .ok_or_else(|| format!("missing declaration for pattern {}", expected.name()))?;
        Ok(match (declaration, actual) {
            (crate::value::Declaration::StructType(decl), Nominal::Struct(actual)) => {
                Rc::ptr_eq(&decl, actual)
            }
            (crate::value::Declaration::EnumType(decl), Nominal::Enum(actual)) => {
                if Rc::ptr_eq(&decl, &actual.definition) {
                    true
                } else if decl.host_definition.is_some() && decl.name == actual.definition.name {
                    if decl.host_definition != actual.definition.host_definition {
                        return Err(format!(
                            "pattern does not match the supplying host contract for {}",
                            decl.name
                        ));
                    }
                    true
                } else {
                    false
                }
            }
            _ => false,
        })
    }

    fn literal_value(&self, literal: &Literal) -> Result<Value, String> {
        let scalar = rils_frontend::constant_data::Scalar::from_literal(literal)
            .ok_or("numeric pattern has no resolved type")?;
        Ok(rils_execution::constant_data::scalar_value(&scalar))
    }
}

pub(super) fn statement_span(statement: &Stmt) -> Span {
    match statement {
        Stmt::Module { span, .. }
        | Stmt::Use { span, .. }
        | Stmt::Let { span, .. }
        | Stmt::Function { span, .. }
        | Stmt::Struct { span, .. }
        | Stmt::Enum { span, .. }
        | Stmt::TypeAlias { span, .. }
        | Stmt::Impl { span, .. }
        | Stmt::Trait { span, .. }
        | Stmt::While { span, .. }
        | Stmt::WhileLet { span, .. }
        | Stmt::Loop { span, .. }
        | Stmt::For { span, .. }
        | Stmt::Return { span, .. }
        | Stmt::Break { span, .. }
        | Stmt::Continue { span, .. } => *span,
        Stmt::Expr { expression, .. } => expression.span(),
    }
}
