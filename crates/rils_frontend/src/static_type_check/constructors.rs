//! Check variant payloads against their instantiated declaration before lowering or execution.
use super::*;

impl Checker<'_> {
    /// Fill open parameters from inference without replacing an alias's fixed arguments.
    fn variant_fields_at(
        &self,
        variant: &crate::analysis::ExternalModuleExport,
        name: &str,
        arguments: &[Type],
        inferred: &Type,
    ) -> Option<Vec<(String, Type)>> {
        let declared =
            self.declaration_types
                .variant_owner_type(variant, name, arguments, &self.module_path);
        let owner = merge_types(&declared, inferred).unwrap_or(declared);
        self.declaration_types
            .resolved_variant_fields(variant, &owner)
    }

    pub(super) fn check_variant_call(
        &mut self,
        callee: &Expr,
        arguments: &[Expr],
        result: &Type,
        span: Span,
    ) -> bool {
        let (name, explicit) = match callee {
            Expr::Variable { name, span } if !self.value_bindings.contains(span) => {
                (name.clone(), &[][..])
            }
            Expr::Path { segments, .. } => (segments.join("::"), &[][..]),
            Expr::GenericPath {
                segments,
                owner_arguments,
                arguments,
                ..
            } => (
                segments.join("::"),
                if segments.len() == 1 {
                    arguments.as_slice()
                } else {
                    owner_arguments.as_slice()
                },
            ),
            _ => return false,
        };
        let Some(variant) = self.declaration_types.variant(&name, &self.module_path) else {
            return false;
        };
        if !matches!(variant.inferred_type, Some(Type::Function { .. })) {
            return false;
        }
        let Some(fields) = self.variant_fields_at(variant, &name, explicit, result) else {
            return false;
        };
        let start = self.diagnostics.len();
        if fields.len() != arguments.len() {
            self.diagnostic(
                format!(
                    "variant `{name}` expects {} arguments, found {}",
                    fields.len(),
                    arguments.len()
                ),
                span,
            );
        } else {
            for ((_, expected), argument) in fields.iter().zip(arguments) {
                self.expect(
                    expected,
                    self.ty(argument),
                    argument.span(),
                    "variant argument",
                );
            }
        }
        self.generic_type_diagnostics
            .extend_from_slice(&self.diagnostics[start..]);
        true
    }

    pub(super) fn check_record_fields(
        &mut self,
        name: &str,
        fields: &[crate::ast::RecordField],
        result: &Type,
        span: Span,
    ) {
        if *result == Type::Unknown {
            return;
        }
        let expected = match self.declaration_types.variant(name, &self.module_path) {
            Some(variant) => self.variant_fields_at(variant, name, &[], result),
            None => self.declaration_types.record_fields(result),
        };
        let Some(expected) = expected else { return };
        let start = self.diagnostics.len();
        let mut supplied = HashSet::new();
        for field in fields {
            if !supplied.insert(field.name.as_str()) {
                self.diagnostic(
                    format!("duplicate field `{}` for `{name}`", field.name),
                    field.name_span,
                );
            } else if let Some((_, ty)) = expected.iter().find(|(name, _)| name == &field.name) {
                let value = field.value.span();
                if self.diagnostics.iter().any(|error| {
                    error.span.source == value.source
                        && value.start <= error.span.start
                        && error.span.end <= value.end
                }) {
                    continue;
                }
                self.expect(
                    ty,
                    self.ty(&field.value),
                    field.value.span(),
                    &format!("field `{}`", field.name),
                );
            } else {
                self.diagnostic(
                    format!("unknown field `{}` for `{name}`", field.name),
                    field.name_span,
                );
            }
        }
        for (field, _) in expected {
            if !supplied.contains(field.as_str()) {
                self.diagnostic(
                    format!("missing field `{field}` when constructing `{name}`"),
                    span,
                );
            }
        }
        self.generic_type_diagnostics
            .extend_from_slice(&self.diagnostics[start..]);
    }
}
