//! Retain canonical associated owners for editor queries, including incomplete members.

use super::*;

impl Analyzer {
    pub(super) fn check_associated_call(&mut self, callee: &Expr) {
        let (Expr::Path { segments, span } | Expr::GenericPath { segments, span, .. }) = callee
        else {
            return;
        };
        let Some(member) = segments.last().filter(|_| segments.len() > 1) else {
            return;
        };
        let owner_end = match callee {
            Expr::GenericPath { member_span, .. } => member_span
                .start
                .checked_sub(2)
                .filter(|end| *end >= span.start),
            _ => span
                .end
                .checked_sub(member.len() + 2)
                .filter(|end| *end >= span.start),
        };
        let Some(owner_end) = owner_end else {
            return;
        };
        if let Some(owner) = self
            .result
            .builtin_associated_owner_at(span.source, owner_end)
            && crate::standard_library::builtin_member_for_type(owner, member).is_some_and(
                |declaration| declaration.kind == rils_builtins::BuiltinMemberKind::Constant,
            )
        {
            self.result.diagnostics.push(AnalysisDiagnostic::error(
                format!(
                    "associated constant `{owner}::{member}` is a value, not a callable function"
                ),
                *span,
            ));
        }
    }

    pub(super) fn associated_path(&mut self, expression: &Expr, segments: &[String]) {
        let Some((member, owner)) = segments.split_last().filter(|(_, owner)| !owner.is_empty())
        else {
            return;
        };
        let arguments = match expression {
            Expr::GenericPath {
                owner_arguments, ..
            } => owner_arguments.clone(),
            _ => Vec::new(),
        };
        let owner = self.declaration_types.associated_owner(
            &Type::Named {
                name: owner.join("::"),
                arguments,
            },
            &self.module_path,
        );
        let span = expression.span();
        // Generated declarations can carry synthetic spans without source text.
        let (owner_end, member_span) = match expression {
            Expr::GenericPath { member_span, .. } => {
                let Some(owner_end) = member_span
                    .start
                    .checked_sub(2)
                    .filter(|end| *end >= span.start)
                else {
                    return;
                };
                (owner_end, *member_span)
            }
            _ => {
                let Some(owner_end) = span
                    .end
                    .checked_sub(member.len() + 2)
                    .filter(|end| *end >= span.start)
                else {
                    return;
                };
                (owner_end, member_name_span(span, member))
            }
        };
        let owner_span = Span::in_source(span.source, span.start, owner_end);
        if matches!(&owner, Type::Named { name, .. } if self.declaration_types.is_declared_type(name))
        {
            return;
        }
        self.result
            .associated_owners
            .insert(owner_span, owner.clone());
        let Some(declaration) = crate::standard_library::builtin_member_for_type(&owner, member)
        else {
            return;
        };
        let Some(ty) = crate::standard_library::builtin_associated_member_type(&owner, member)
        else {
            return;
        };
        let constant = declaration.kind == rils_builtins::BuiltinMemberKind::Constant;
        self.result.symbols.push(SymbolOccurrence {
            is_derive_generated: self.inside_derive,
            external_function: None,
            name: member.clone(),
            span: member_span,
            definition_span: None,
            symbol_id: None,
            definition_id: None,
            kind: if constant {
                SymbolKind::Variable
            } else {
                SymbolKind::Method
            },
            is_definition: false,
            inferred_type: Some(ty.clone()),
            detail: Some(if constant {
                format!("const {owner}::{member}: {ty}")
            } else {
                callable_detail(member, &ty)
            }),
            container: Some(SymbolContainer::Type(owner.to_string())),
        });
    }
}

impl DocumentAnalysis {
    /// Canonical standard-library owner of an associated path ending immediately before `::`.
    pub fn builtin_associated_owner_at(&self, source: SourceId, end: usize) -> Option<&Type> {
        self.associated_owners
            .iter()
            .find_map(|(span, ty)| (span.source == source && span.end == end).then_some(ty))
    }
}
