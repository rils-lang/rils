//! Recheck generic shared projections when concrete type arguments are known.

use super::*;

/// A projection whose permissions depend on a generic function's arguments.
/// The expression and span identify the original source, not a generated copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharedProjectionConstraint {
    pub expression: crate::ExprId,
    pub span: Span,
    pub module_path: Vec<String>,
    pub value_type: Type,
    pub access: SharedAccess,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SharedAccess {
    Projection(Vec<SharedProjectionStep>),
    Clone,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharedProjectionStep {
    pub object_type: Type,
    pub explicit_dereference: bool,
}

#[derive(Clone, Debug)]
pub(crate) enum PendingOwner {
    Function(Span),
    Method {
        source_method: crate::semantic::SourceMethodId,
        name_span: Span,
    },
}

impl PendingOwner {
    pub(crate) fn span(&self) -> Span {
        match self {
            Self::Function(span)
            | Self::Method {
                name_span: span, ..
            } => *span,
        }
    }
}

pub(crate) struct PendingProjection {
    pub owner: PendingOwner,
    pub constraint: SharedProjectionConstraint,
}

/// Check shared-reference extraction and cloning permissions once concrete type
/// arguments are known. Both proven mutable-reference leaks and remaining
/// unresolved types on a shared path (or unresolved receivers hiding a mutable
/// reference) are rejected statically.
pub fn check_shared_projection(
    declarations: &crate::semantic::DeclarationTypeResolver,
    constraint: &SharedProjectionConstraint,
    bindings: &HashMap<String, Type>,
) -> Option<AnalysisDiagnostic> {
    let mut unresolved_step = false;
    let (shared, message, clone) = match &constraint.access {
        SharedAccess::Clone => (
            true,
            "cannot clone a mutable reference through a shared reference",
            true,
        ),
        SharedAccess::Projection(path) => (
            path.iter().any(|step| {
                let mut ty = declarations.resolve(
                    &step.object_type.substitute(bindings),
                    &constraint.module_path,
                );
                let mut visited = HashSet::new();
                for _ in 0..32 {
                    if !visited.insert(ty.to_string()) {
                        break;
                    }
                    if let Type::Reference { mutable, inner } = ty {
                        if !mutable {
                            return true;
                        }
                        if step.explicit_dereference {
                            break;
                        }
                        ty = *inner;
                    } else if let Some(inner) = declarations.deref_target(&ty) {
                        if !declarations.implements_deref_mut(&ty) {
                            return true;
                        }
                        if step.explicit_dereference {
                            break;
                        }
                        ty = inner;
                    } else {
                        if super::reference_permissions::is_unresolved_root_type(declarations, &ty)
                        {
                            unresolved_step = true;
                        }
                        break;
                    }
                }
                false
            }),
            "cannot extract a mutable reference through a shared reference",
            false,
        ),
    };
    let value_type = constraint.value_type.substitute(bindings);
    let carries = if clone {
        super::reference_permissions::clone_carries_mutable_reference(
            declarations,
            &constraint.module_path,
            &value_type,
        )
    } else {
        carries_mutable_reference(declarations, &constraint.module_path, &value_type)
    };
    if shared && carries {
        return Some(AnalysisDiagnostic::error(message, constraint.span));
    }
    if shared
        && super::reference_permissions::contains_unresolved_type(
            declarations,
            &constraint.module_path,
            &value_type,
            clone,
        )
    {
        let resolved = declarations.resolve(&value_type, &constraint.module_path);
        return Some(AnalysisDiagnostic::error(
            format!("cannot verify shared reference permissions for unresolved type `{resolved}`"),
            constraint.span,
        ));
    }
    if !shared && carries && unresolved_step {
        return Some(AnalysisDiagnostic::error(
            "cannot verify shared reference permissions through an unresolved receiver type",
            constraint.span,
        ));
    }
    None
}

impl Checker<'_> {
    pub(super) fn record_shared_projection(&mut self, expression: &Expr) {
        let Some(owner) = self.deferred_owner.clone() else {
            return;
        };
        let Some(value_type) = self.expression_types.get(expression).cloned() else {
            return;
        };
        let mut path_types = Vec::new();
        let mut current = expression;
        loop {
            let object = match current {
                Expr::Member { object, .. } | Expr::Index { object, .. } => object.as_ref(),
                Expr::Unary {
                    operator: UnaryOp::Dereference,
                    operand,
                    ..
                } => operand.as_ref(),
                _ => break,
            };
            if let Some(ty) = self.expression_types.get(object) {
                path_types.push(SharedProjectionStep {
                    object_type: ty.clone(),
                    explicit_dereference: matches!(current, Expr::Unary { .. }),
                });
            }
            current = object;
        }
        let expression_id = self
            .expression_types
            .id(expression)
            .expect("checked projection belongs to the indexed program");
        self.deferred_projections.push(PendingProjection {
            owner,
            constraint: SharedProjectionConstraint {
                expression: expression_id,
                span: expression.span(),
                module_path: self.module_path.clone(),
                value_type,
                access: SharedAccess::Projection(path_types),
            },
        });
    }

    pub(super) fn record_shared_clone(&mut self, expression: &Expr, owner_type: &Type) {
        let Some(owner) = self.deferred_owner.clone() else {
            return;
        };
        let expression_id = self
            .expression_types
            .id(expression)
            .expect("checked clone belongs to the indexed program");
        self.deferred_projections.push(PendingProjection {
            owner,
            constraint: SharedProjectionConstraint {
                expression: expression_id,
                span: expression.span(),
                module_path: self.module_path.clone(),
                value_type: owner_type.clone(),
                access: SharedAccess::Clone,
            },
        });
    }
}
