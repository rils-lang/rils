//! Retain constructor identity through imports and lexical bindings.

use super::*;

pub(super) fn standard_constructor(path: &str) -> Option<&'static str> {
    let (owner, member) = rils_builtins::builtin_variant(path)?;
    matches!(
        (owner.path, member.name),
        ("Option", "Some" | "None") | ("Result", "Ok" | "Err")
    )
    .then_some(member.name)
}

impl Inferencer<'_> {
    /// Keep both branches of a specialized native sum, including the inactive branch.
    pub(super) fn sum_instance_type(&self, callee: &Expr, inferred: Type) -> Type {
        let (segments, arguments) = match callee {
            Expr::Path { segments, .. } => (segments, &[][..]),
            Expr::GenericPath {
                segments,
                owner_arguments,
                arguments,
                ..
            } => (
                segments,
                if segments.len() == 1 {
                    arguments.as_slice()
                } else {
                    owner_arguments.as_slice()
                },
            ),
            _ => return inferred,
        };
        let Some(declared) = self.declaration_types.variant_constructor_type(
            &segments.join("::"),
            arguments,
            &self.module_path,
        ) else {
            return inferred;
        };
        merge_types(&declared, &inferred).unwrap_or(declared)
    }

    pub(super) fn imported_sum_constructor(&self, path: &str) -> Option<&'static str> {
        let canonical = self.declaration_types.variant_path(path, &self.module_path);
        standard_constructor(
            &canonical
                .map(|path| path.join("::"))
                .unwrap_or_else(|| path.to_owned()),
        )
    }

    pub(super) fn sum_constructor(&self, callee: &Expr) -> Option<&'static str> {
        match callee {
            Expr::Variable { name, .. } => self.lookup(name)?.constructor,
            Expr::Path { segments, .. } | Expr::GenericPath { segments, .. } => {
                let segments = self
                    .host_types
                    .resolved_expression_path(callee)
                    .unwrap_or(segments);
                self.imported_sum_constructor(&segments.join("::"))
            }
            _ => None,
        }
    }
}
