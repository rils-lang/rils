//! Source type access remains separate from internal declaration identities.

use super::*;

impl Checker<'_> {
    pub(super) fn visibility_error(&mut self, message: String, span: Span) {
        self.visibility_diagnostics
            .push(AnalysisDiagnostic::error(message.clone(), span));
        self.diagnostic(message, span);
    }

    pub(super) fn check_function_path_visibility(&mut self, name: &str, span: Span) {
        // Generic paths include their type arguments in the expression span,
        // whereas symbol references retain just the source identifier.
        let name_span = Span::in_source(span.source, span.start, span.start + name.len());
        if let Some(path) = self.declaration_types.inaccessible_function_path(
            name,
            &self.module_path,
            self.function_bindings.get(&name_span).copied(),
        ) {
            self.visibility_error(format!("function path `{path}` is private"), span);
        }
    }

    pub(super) fn check_type_path_visibility(&mut self, name: &str, span: Span) {
        if let Some(path) = self
            .declaration_types
            .inaccessible_type_path(name, &self.module_path)
        {
            self.visibility_error(format!("type path `{path}` is private"), span);
        }
    }

    fn check_type_visibility(&mut self, ty: &Type, span: Span) {
        if let Some(message) = self
            .declaration_types
            .projection_error(&self.expand(&self.syntax_type(ty)))
        {
            self.generic_type_diagnostics
                .push(AnalysisDiagnostic::error(message.clone(), span));
            self.diagnostic(message, span);
        }
        if let Some(path) = self
            .declaration_types
            .inaccessible_type(ty, &self.module_path)
        {
            self.visibility_error(format!("type path `{path}` is private"), span);
        }
    }

    pub(super) fn check_statement_type_visibility(&mut self, statement: &Stmt) {
        let mut types = Vec::new();
        match statement {
            Stmt::Let {
                type_annotation: Some(ty),
                span,
                ..
            }
            | Stmt::TypeAlias {
                target: ty, span, ..
            } => types.push((ty, *span)),
            Stmt::Function {
                parameters,
                return_type,
                span,
                ..
            } => {
                types.extend(parameters.iter().filter_map(|parameter| {
                    parameter
                        .type_annotation
                        .as_ref()
                        .map(|ty| (ty, parameter.span))
                }));
                types.extend(return_type.iter().map(|ty| (ty, *span)));
            }
            Stmt::Struct { fields, .. } => types.extend(
                fields
                    .iter()
                    .map(|field| (&field.type_annotation, field.span)),
            ),
            Stmt::Enum { variants, .. } => {
                for variant in variants {
                    match variant {
                        crate::ast::EnumVariant::Tuple { fields, span, .. } => {
                            types.extend(fields.iter().map(|ty| (ty, *span)))
                        }
                        crate::ast::EnumVariant::Record { fields, .. } => types.extend(
                            fields
                                .iter()
                                .map(|field| (&field.type_annotation, field.span)),
                        ),
                        _ => {}
                    }
                }
            }
            Stmt::Impl {
                target,
                methods,
                associated_types,
                span,
                ..
            } => {
                types.push((target, *span));
                for method in methods {
                    let saved = self.generic_bounds.clone();
                    self.generic_bounds.extend(
                        method
                            .generic_parameters
                            .iter()
                            .map(|parameter| (parameter.name.clone(), parameter.bounds.clone())),
                    );
                    for (ty, span) in method
                        .parameters
                        .iter()
                        .filter_map(|parameter| {
                            parameter
                                .type_annotation
                                .as_ref()
                                .map(|ty| (ty, parameter.span))
                        })
                        .chain(method.return_type.iter().map(|ty| (ty, method.span)))
                    {
                        self.check_type_visibility(ty, span);
                    }
                    self.generic_bounds = saved;
                }
                types.extend(
                    associated_types
                        .iter()
                        .filter_map(|item| item.value.as_ref().map(|ty| (ty, item.span))),
                );
            }
            Stmt::Trait {
                methods,
                associated_types,
                ..
            } => {
                for method in methods {
                    let saved = self.generic_bounds.clone();
                    self.generic_bounds.extend(
                        method
                            .generic_parameters
                            .iter()
                            .map(|parameter| (parameter.name.clone(), parameter.bounds.clone())),
                    );
                    for (ty, span) in method
                        .parameters
                        .iter()
                        .filter_map(|parameter| {
                            parameter
                                .type_annotation
                                .as_ref()
                                .map(|ty| (ty, parameter.span))
                        })
                        .chain(method.return_type.iter().map(|ty| (ty, method.span)))
                    {
                        self.check_type_visibility(ty, span);
                    }
                    self.generic_bounds = saved;
                }
                types.extend(
                    associated_types
                        .iter()
                        .filter_map(|item| item.value.as_ref().map(|ty| (ty, item.span))),
                );
            }
            _ => {}
        }
        for (ty, span) in types {
            self.check_type_visibility(ty, span);
        }
    }
}
