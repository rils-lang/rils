//! Reference permissions along projected places.

use super::*;

impl Checker<'_> {
    // An owned aggregate may be immutable while one of its fields contains
    // an independent mutable reference. A shared reference on the path,
    // however, cannot be used to regain mutable access through such a field.
    pub(super) fn place_allows_mutation(&self, target: &Expr, root_mutable: bool) -> bool {
        fn access(checker: &Checker<'_>, expression: &Expr, root_mutable: bool) -> (bool, bool) {
            let object = match expression {
                Expr::Member { object, .. } | Expr::Index { object, .. } => object.as_ref(),
                Expr::Unary {
                    operator: UnaryOp::Dereference,
                    operand,
                    ..
                } => operand.as_ref(),
                _ => return (root_mutable, false),
            };
            let (mut writable, mut shared) = access(checker, object, root_mutable);
            let mut ty = checker.expression_types.get(object);
            while let Some(Type::Reference { mutable, inner }) = ty {
                if *mutable {
                    writable = !shared;
                } else {
                    writable = false;
                    shared = true;
                }
                if matches!(expression, Expr::Unary { .. }) {
                    break;
                }
                ty = Some(inner);
            }
            (writable, shared)
        }
        if matches!(target, Expr::Variable { .. }) {
            return root_mutable
                || matches!(
                    self.expression_types.get(target),
                    Some(Type::Reference { mutable: true, .. })
                );
        }
        access(self, target, root_mutable).0
    }

    // Reading a place through a shared reference must not extract a mutable
    // reference hidden in the projected value. Shared references themselves
    // are safe to copy; dereferencing one later is checked independently.
    pub(super) fn carries_mutable_reference(&self, ty: &Type) -> bool {
        fn carries_mutable_reference(
            checker: &Checker<'_>,
            ty: &Type,
            visiting: &mut HashSet<Type>,
        ) -> bool {
            let ty = checker.declaration_types.resolve(
                &ty.substitute(&checker.generic_assumptions),
                checker.module_path,
            );
            let carries = |ty: &Type, visiting: &mut HashSet<Type>| {
                carries_mutable_reference(checker, ty, visiting)
            };
            match &ty {
                Type::Reference { mutable, .. } => *mutable,
                Type::Tuple(elements) => elements.iter().any(|item| carries(item, visiting)),
                Type::Array { element, .. }
                | Type::ArrayParameter { element, .. }
                | Type::Slice(element)
                | Type::Option(element) => carries(element, visiting),
                Type::Result(ok, err) => carries(ok, visiting) || carries(err, visiting),
                Type::Named { .. } => {
                    // Inspect instantiated fields and every enum variant, not
                    // type arguments: an unused parameter carries no value.
                    // Unknown/native declarations are checked at execution.
                    if visiting.len() >= 64 || !visiting.insert(ty.clone()) {
                        return false;
                    }
                    let mut found = false;
                    checker
                        .declaration_types
                        .copy_types()
                        .fields_satisfy(&ty, |field| {
                            found |= carries(field, visiting);
                            true
                        });
                    visiting.remove(&ty);
                    found
                }
                _ => false,
            }
        }

        carries_mutable_reference(self, ty, &mut HashSet::new())
    }

    pub(super) fn check_shared_reference_extraction(&mut self, expression: &Expr) {
        fn shared_path(checker: &Checker<'_>, expression: &Expr) -> bool {
            let object = match expression {
                Expr::Member { object, .. } | Expr::Index { object, .. } => object.as_ref(),
                Expr::Unary {
                    operator: UnaryOp::Dereference,
                    operand,
                    ..
                } => operand.as_ref(),
                _ => return false,
            };
            let mut ty = checker.expression_types.get(object);
            while let Some(Type::Reference { mutable, inner }) = ty {
                if !mutable {
                    return true;
                }
                ty = Some(inner);
            }
            shared_path(checker, object)
        }

        let Some(ty) = self.expression_types.get(expression) else {
            return;
        };
        if self.carries_mutable_reference(ty) && shared_path(self, expression) {
            self.diagnostic(
                "cannot extract a mutable reference through a shared reference",
                expression.span(),
            );
        }
    }
}
