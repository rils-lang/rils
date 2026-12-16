//! Source type access remains separate from internal declaration identities.

use super::*;

impl Checker<'_> {
    pub(super) fn check_field_access(&mut self, owner: &Type, name: &str, span: Span) {
        if let Some((visibility, false)) =
            self.declaration_types
                .field_access(owner, name, &self.module_path, span.source)
        {
            let reason = visibility_reason(&visibility);
            self.visibility_error(format!("field `{name}` of `{owner}` is {reason}"), span);
        }
    }

    pub(super) fn check_inherent_method_access(&mut self, owner: &Type, name: &str, span: Span) {
        if let Some((visibility, false)) = self.declaration_types.inherent_method_access(
            owner,
            name,
            &self.module_path,
            span.source,
        ) {
            let reason = visibility_reason(&visibility);
            self.visibility_error(format!("method `{name}` of `{owner}` is {reason}"), span);
        }
    }

    pub(super) fn check_inherent_associated_method_access(
        &mut self,
        segments: &[String],
        owner_arguments: &[Type],
        span: Span,
    ) {
        let Some((member, owner_segments)) = segments.split_last() else {
            return;
        };
        if owner_segments.is_empty() {
            return;
        }
        let owner = self.syntax_type(&Type::Named {
            name: owner_segments.join("::"),
            arguments: owner_arguments.to_vec(),
        });
        if let Some((visibility, false)) = self.declaration_types.inherent_associated_method_access(
            &owner,
            member,
            &self.module_path,
            span.source,
        ) {
            let reason = visibility_reason(&visibility);
            self.visibility_error(format!("method `{member}` of `{owner}` is {reason}"), span);
        }
    }

    pub(super) fn check_pattern_fields(&mut self, pattern: &crate::ast::Pattern) {
        use crate::ast::Pattern;
        match pattern {
            Pattern::Record {
                path,
                fields,
                field_spans,
                ..
            } => {
                let owner = self.declaration_types.constructor_type(
                    &path.join("::"),
                    &[],
                    &self.module_path,
                );
                for ((name, child), span) in fields.iter().zip(field_spans) {
                    self.check_field_access(&owner, name, *span);
                    self.check_pattern_fields(child);
                }
            }
            Pattern::At { pattern, .. } => self.check_pattern_fields(pattern),
            Pattern::Or { patterns, .. } => {
                for child in patterns {
                    self.check_pattern_fields(child);
                }
            }
            Pattern::Tuple { elements, .. } | Pattern::Array { elements, .. } => {
                for child in elements {
                    self.check_pattern_fields(child);
                }
            }
            Pattern::TupleVariant { fields, .. } => {
                for child in fields {
                    self.check_pattern_fields(child);
                }
            }
            _ => {}
        }
    }

    pub(super) fn visibility_error(&mut self, message: String, span: Span) {
        self.visibility_diagnostics
            .push(AnalysisDiagnostic::error(message.clone(), span));
        self.diagnostic(message, span);
    }

    pub(super) fn check_function_path_visibility(&mut self, name: &str, span: Span) {
        if let Some(path) = self.declaration_types.inaccessible_function_path(
            name,
            &self.module_path,
            self.function_bindings.get(name, span),
        ) {
            self.visibility_error(format!("function path `{path}` is private"), span);
        }
    }

    pub(super) fn check_type_path_visibility(&mut self, name: &str, span: Span) {
        let segments = name.split("::").map(str::to_owned).collect::<Vec<_>>();
        if let Some(dep) = self
            .declaration_types
            .packages
            .external_package_via_crate(&self.module_path, &segments)
        {
            self.visibility_error(
                format!(
                    "external package `{dep}` cannot be referenced via `crate::{dep}`; use `{dep}::...` directly"
                ),
                span,
            );
            return;
        }
        if let Some(path) = self
            .declaration_types
            .inaccessible_type_path(name, &self.module_path)
        {
            self.visibility_error(format!("type path `{path}` is private"), span);
        }
    }

    pub(super) fn check_type_visibility(&mut self, ty: &Type, span: Span) {
        if let Some(dep) = self.external_package_type_via_crate(ty) {
            self.visibility_error(
                format!(
                    "external package `{dep}` cannot be referenced via `crate::{dep}`; use `{dep}::...` directly"
                ),
                span,
            );
            return;
        }
        self.check_type_application(ty, span);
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

    fn external_package_type_via_crate(&self, ty: &Type) -> Option<String> {
        match ty {
            Type::Named { name, arguments } => {
                let segments = name.split("::").map(str::to_owned).collect::<Vec<_>>();
                if let Some(dep) = self
                    .declaration_types
                    .packages
                    .external_package_via_crate(&self.module_path, &segments)
                {
                    return Some(dep.to_owned());
                }
                arguments
                    .iter()
                    .find_map(|arg| self.external_package_type_via_crate(arg))
            }
            Type::Option(inner)
            | Type::Slice(inner)
            | Type::Array { element: inner, .. }
            | Type::ArrayParameter { element: inner, .. }
            | Type::Reference { inner, .. } => self.external_package_type_via_crate(inner),
            Type::Result(ok, err) => self
                .external_package_type_via_crate(ok)
                .or_else(|| self.external_package_type_via_crate(err)),
            Type::Tuple(items) => items
                .iter()
                .find_map(|item| self.external_package_type_via_crate(item)),
            Type::Function {
                parameters,
                return_type,
            } => parameters
                .iter()
                .flatten()
                .find_map(|param| self.external_package_type_via_crate(param))
                .or_else(|| self.external_package_type_via_crate(return_type)),
            Type::ConstrainedTrait {
                name,
                arguments,
                bindings,
            } => {
                let segments = name.split("::").map(str::to_owned).collect::<Vec<_>>();
                if let Some(dep) = self
                    .declaration_types
                    .packages
                    .external_package_via_crate(&self.module_path, &segments)
                {
                    return Some(dep.to_owned());
                }
                arguments
                    .iter()
                    .find_map(|arg| self.external_package_type_via_crate(arg))
                    .or_else(|| {
                        bindings
                            .iter()
                            .find_map(|(_, ty)| self.external_package_type_via_crate(ty))
                    })
            }
            Type::Associated {
                base,
                trait_name,
                trait_arguments,
                arguments,
                ..
            } => {
                if let Some(trait_name) = trait_name {
                    let segments = trait_name
                        .split("::")
                        .map(str::to_owned)
                        .collect::<Vec<_>>();
                    if let Some(dep) = self
                        .declaration_types
                        .packages
                        .external_package_via_crate(&self.module_path, &segments)
                    {
                        return Some(dep.to_owned());
                    }
                }
                self.external_package_type_via_crate(base)
                    .or_else(|| {
                        trait_arguments
                            .iter()
                            .find_map(|arg| self.external_package_type_via_crate(arg))
                    })
                    .or_else(|| {
                        arguments
                            .iter()
                            .find_map(|arg| self.external_package_type_via_crate(arg))
                    })
            }
            _ => None,
        }
    }

    pub(super) fn check_statement_type_visibility(&mut self, statement: &Stmt) {
        let mut check_scope = |visibility: &crate::ast::Visibility, span: Span| {
            if matches!(visibility, crate::ast::Visibility::Restricted(_))
                && let Err(reason) = self.declaration_types.validate_visibility(
                    visibility,
                    &self.module_path,
                    span.source,
                )
            {
                self.visibility_error(format!("{visibility}: {reason}"), span);
            }
        };
        if let Some(visibility) = statement.visibility() {
            check_scope(&visibility, statement.span());
        }
        if let Stmt::Struct { fields, .. } = statement {
            for field in fields {
                check_scope(&field.visibility, field.span);
            }
        }
        if let Stmt::Impl {
            trait_name: None,
            methods,
            ..
        } = statement
        {
            for method in methods {
                check_scope(&method.visibility, method.span);
            }
        }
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

fn visibility_reason(visibility: &crate::ast::Visibility) -> String {
    match visibility {
        crate::ast::Visibility::Private => "private".to_string(),
        crate::ast::Visibility::Restricted(crate::ast::VisibilityScope::Crate) => {
            "restricted to its declaring package".into()
        }
        _ => format!("restricted by `{visibility}`"),
    }
}
