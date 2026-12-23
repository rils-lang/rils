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
        if let Expr::Path { segments, .. } | Expr::GenericPath { segments, .. } = expression
            && let Some(dep) = self
                .declaration_types
                .packages
                .external_package_via_crate(&self.module_path, segments)
        {
            let error = crate::analysis::AnalysisDiagnostic::error(
                format!(
                    "external package `{dep}` cannot be referenced via `crate::{dep}`; use `{dep}::...` directly"
                ),
                span,
            );
            self.unresolved.insert(id, (span, error));
            return;
        }
        let owner = match expression {
            Expr::Path { segments, .. } => self.associated_owner(segments, &[]),
            Expr::GenericPath {
                segments,
                owner_arguments,
                ..
            } => self.associated_owner(segments, owner_arguments),
            _ => None,
        };
        let reason = owner
            .map(|owner| self.missing_inherent_bound(&self.with_parameter_bounds(&owner), member))
            .unwrap_or_default();
        let member_span = match expression {
            Expr::GenericPath { member_span, .. } => *member_span,
            _ => crate::analysis::member_name_span(span, member),
        };
        let error = crate::analysis::AnalysisDiagnostic::error(
            format!("cannot resolve value path `{path}`{reason}"),
            member_span,
        );
        self.unresolved.insert(id, (span, error));
    }

    fn missing_inherent_bound(&self, target: &Type, name: &str) -> String {
        let target = self.declaration_types.member_target(target, name);
        self.declaration_types
            .inherent_method_template(target, name)
            .and_then(|instance| instance.missing_bounds.into_iter().next())
            .map(|(actual, required)| {
                format!(": `{actual}` does not implement required trait `{required}`")
            })
            .unwrap_or_default()
    }

    pub(super) fn unresolved_member(
        &mut self,
        id: ExprId,
        span: Span,
        name: &str,
        receiver: &Type,
    ) {
        let reason = self.missing_inherent_bound(receiver, name);
        let error = crate::analysis::AnalysisDiagnostic::error(
            format!("cannot resolve member `{name}` on `{receiver}`{reason}"),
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
