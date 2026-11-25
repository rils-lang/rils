//! Keep declaration lookup independent of contextual type inference. A type
//! annotation can specialize a real function but cannot establish its existence.
use super::*;

impl Inferencer<'_> {
    pub(super) fn record_unresolved_path(&mut self, id: ExprId, expression: &Expr) {
        let (path, member) = match expression {
            Expr::Path { segments, .. } | Expr::GenericPath { segments, .. } => {
                let Some(member) = segments.last() else {
                    return;
                };
                (segments.join("::"), member)
            }
            Expr::QualifiedPath {
                target,
                trait_name,
                member,
                ..
            } => (format!("<{target} as {trait_name}>::{member}"), member),
            _ => return,
        };
        let span = expression.span();
        let error = crate::analysis::AnalysisDiagnostic::error(
            format!("cannot resolve value path `{path}`"),
            crate::analysis::member_name_span(span, member),
        );
        self.unresolved.insert(id, (span, error));
    }

    pub(super) fn unresolved_member(
        &mut self,
        id: ExprId,
        span: Span,
        name: &str,
        receiver: &Type,
    ) {
        let error = crate::analysis::AnalysisDiagnostic::error(
            format!("cannot resolve member `{name}` on `{receiver}`"),
            crate::analysis::member_name_span(span, name),
        );
        self.unresolved.insert(id, (span, error));
    }

    pub(super) fn check_call_target(&mut self, callee: &Expr, ty: &Type) {
        let id = self.expression_ids.id(callee);
        if self.unresolved.contains_key(&id) || matches!(ty, Type::Function { .. }) {
            return;
        }
        let ty = self
            .bound_receiver(ty)
            .unwrap_or_else(|| self.resolve_type(ty));
        if matches!(&ty, Type::BoundVariable { bounds, .. } if bounds.iter().any(|bound| crate::semantic::callable_contract_signature(bound).is_some()))
        {
            return;
        }
        let span = callee.span();
        let message = if ty == Type::Unknown {
            "cannot resolve call target".into()
        } else {
            format!("value of type `{ty}` is not callable")
        };
        self.unresolved.insert(
            id,
            (
                span,
                crate::analysis::AnalysisDiagnostic::error(message, span),
            ),
        );
    }
}
