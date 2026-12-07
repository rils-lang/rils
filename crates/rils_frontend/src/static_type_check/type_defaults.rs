//! Validate default types and nominal applications in the shared checker.
use super::*;

impl Checker<'_> {
    pub(super) fn check_constructor_application(&mut self, expression: &Expr) {
        if let Expr::GenericPath {
            segments,
            owner_arguments,
            arguments,
            span,
            ..
        } = expression
            && let path = segments.join("::")
            && let Some(variant) = self.declaration_types.variant(&path, &self.module_path)
        {
            let variant_module_path = variant.module_path.clone();
            let variant_arguments = if segments.len() == 1 {
                arguments
            } else {
                if !arguments.is_empty() {
                    let message = format!(
                        "enum variant `{path}` does not accept its own type arguments; place them on the enum type"
                    );
                    self.generic_type_diagnostics
                        .push(AnalysisDiagnostic::error(message.clone(), *span));
                    self.diagnostic(message, *span);
                }
                owner_arguments
            };
            let owner = path
                .rsplit_once("::")
                .map_or(variant_module_path.as_str(), |(owner, _)| owner);
            if !variant_arguments.is_empty()
                && let Some((minimum, maximum)) = self
                    .declaration_types
                    .type_parameter_range(owner, &self.module_path)
                && !(minimum..=maximum).contains(&variant_arguments.len())
            {
                let message = format!(
                    "`{}` expects {minimum}..={maximum} type arguments, found {}",
                    owner,
                    variant_arguments.len()
                );
                self.generic_type_diagnostics
                    .push(AnalysisDiagnostic::error(message.clone(), *span));
                self.diagnostic(message, *span);
            }
        }
        if matches!(
            expression,
            Expr::RecordLiteral { .. }
                | Expr::Call { .. }
                | Expr::Path { .. }
                | Expr::GenericPath { .. }
        ) {
            let actual = self.ty(expression);
            if matches!(&actual, Type::Named { .. }) && actual.is_concrete_type() {
                // Inferred expressions already carry canonical declaration identities.
                if let Some(message) = self
                    .declaration_types
                    .canonical_type_application_error(&actual)
                {
                    self.generic_type_diagnostics
                        .push(AnalysisDiagnostic::error(
                            message.clone(),
                            expression.span(),
                        ));
                    self.diagnostic(message, expression.span());
                }
            }
        }
    }

    pub(super) fn check_type_application(&mut self, ty: &Type, span: Span) {
        if let Some(message) = self
            .declaration_types
            .type_application_error(ty, &self.module_path)
        {
            self.generic_type_diagnostics
                .push(AnalysisDiagnostic::error(message.clone(), span));
            self.diagnostic(message, span);
        }
    }

    pub(super) fn check_parameter_defaults(&mut self, statement: &Stmt) {
        let parameters = match statement {
            Stmt::Struct {
                generic_parameters, ..
            }
            | Stmt::Enum {
                generic_parameters, ..
            }
            | Stmt::Trait {
                generic_parameters, ..
            }
            | Stmt::TypeAlias {
                generic_parameters, ..
            } => generic_parameters,
            _ => return,
        };
        for parameter in parameters {
            let Some(default) = &parameter.default else {
                continue;
            };
            self.check_type_application(default, parameter.span);
            let actual = self.syntax_type(default);
            if !actual.is_concrete_type() {
                continue;
            }
            for bound in &parameter.bounds {
                let required = self.syntax_type(bound);
                if required.is_concrete_type()
                    && self.declaration_types.trait_obligation(&actual, &required)
                        != crate::semantic::TraitObligation::Satisfied
                {
                    let message = format!(
                        "default type `{actual}` does not implement required trait `{required}`"
                    );
                    self.generic_type_diagnostics
                        .push(AnalysisDiagnostic::error(message.clone(), parameter.span));
                    self.diagnostic(message, parameter.span);
                }
            }
        }
    }
}
