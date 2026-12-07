//! Reference permissions along projected places.

use super::*;

/// Return whether the resolved, inspectable fields contain a mutable reference.
/// Unknown and opaque layouts require separate runtime or host guarantees.
pub(crate) fn carries_mutable_reference(
    declarations: &crate::semantic::DeclarationTypeResolver,
    module: &[String],
    ty: &Type,
) -> bool {
    visit_mutable_reference(declarations, module, ty, false, &mut HashSet::new())
}

/// For Clone, follow standard containers and derived fieldwise implementations;
/// user-written methods may choose not to copy any reference-bearing field.
pub(crate) fn clone_carries_mutable_reference(
    declarations: &crate::semantic::DeclarationTypeResolver,
    module: &[String],
    ty: &Type,
) -> bool {
    visit_mutable_reference(declarations, module, ty, true, &mut HashSet::new())
}

fn visit_mutable_reference(
    declarations: &crate::semantic::DeclarationTypeResolver,
    module: &[String],
    ty: &Type,
    clone: bool,
    visiting: &mut HashSet<Type>,
) -> bool {
    let ty = declarations.resolve(ty, module);
    match &ty {
        Type::Reference { mutable, .. } => *mutable,
        Type::Tuple(elements) => elements
            .iter()
            .any(|item| visit_mutable_reference(declarations, module, item, clone, visiting)),
        Type::Array { element, .. }
        | Type::ArrayParameter { element, .. }
        | Type::Slice(element)
        | Type::Option(element) => {
            visit_mutable_reference(declarations, module, element, clone, visiting)
        }
        Type::Result(ok, err) => {
            visit_mutable_reference(declarations, module, ok, clone, visiting)
                || visit_mutable_reference(declarations, module, err, clone, visiting)
        }
        Type::Named { name, arguments } => {
            if !declarations.is_declared_type(name) && !arguments.is_empty() {
                return arguments.iter().any(|argument| {
                    visit_mutable_reference(declarations, module, argument, clone, visiting)
                });
            }
            if clone && !declarations.has_derived_builtin_trait(&ty, "Clone") {
                return false;
            }
            if visiting.len() >= 64 || !visiting.insert(ty.clone()) {
                return false;
            }
            let mut found = false;
            declarations.copy_types().fields_satisfy(&ty, |field| {
                found |= visit_mutable_reference(declarations, module, field, clone, visiting);
                true
            });
            visiting.remove(&ty);
            found
        }
        _ => false,
    }
}

pub(crate) fn is_unresolved_root_type(
    declarations: &crate::semantic::DeclarationTypeResolver,
    ty: &Type,
) -> bool {
    match ty {
        Type::Unknown
        | Type::Variable(_)
        | Type::BoundVariable { .. }
        | Type::Associated { .. } => true,
        Type::Named { name, .. } => {
            !declarations.is_declared_type(name)
                && !declarations.is_host_type(name)
                && crate::standard_library::builtin_type_name(name).is_none()
        }
        _ => false,
    }
}

/// Return whether any inspectable type component remains unresolved, preventing
/// static proof that no mutable reference can leak through a shared reference.
pub(crate) fn contains_unresolved_type(
    declarations: &crate::semantic::DeclarationTypeResolver,
    module: &[String],
    ty: &Type,
    clone: bool,
) -> bool {
    fn visit(
        declarations: &crate::semantic::DeclarationTypeResolver,
        module: &[String],
        ty: &Type,
        clone: bool,
        visiting: &mut HashSet<Type>,
    ) -> bool {
        let ty = declarations.resolve(ty, module);
        match &ty {
            Type::Unknown
            | Type::Variable(_)
            | Type::BoundVariable { .. }
            | Type::Associated { .. } => true,
            Type::Reference { mutable, .. } => {
                // A concrete shared or mutable reference is already decided by
                // `visit_mutable_reference`; its inner type does not make the
                // reference itself unresolved.
                let _ = mutable;
                false
            }
            Type::Tuple(elements) => elements
                .iter()
                .any(|item| visit(declarations, module, item, clone, visiting)),
            Type::Array { element, .. }
            | Type::ArrayParameter { element, .. }
            | Type::Slice(element)
            | Type::Option(element) => visit(declarations, module, element, clone, visiting),
            Type::Result(ok, err) => {
                visit(declarations, module, ok, clone, visiting)
                    || visit(declarations, module, err, clone, visiting)
            }
            Type::Named { name, arguments } => {
                if declarations.is_host_type(name) {
                    return false;
                }
                if !declarations.is_declared_type(name) {
                    if crate::standard_library::builtin_type_name(name).is_none() {
                        return true;
                    }
                    return arguments
                        .iter()
                        .any(|argument| visit(declarations, module, argument, clone, visiting));
                }
                if clone && !declarations.has_derived_builtin_trait(&ty, "Clone") {
                    return false;
                }
                if visiting.len() >= 64 || !visiting.insert(ty.clone()) {
                    return false;
                }
                let mut unresolved = false;
                declarations.copy_types().fields_satisfy(&ty, |field| {
                    unresolved |= visit(declarations, module, field, clone, visiting);
                    true
                });
                visiting.remove(&ty);
                unresolved
            }
            _ => false,
        }
    }
    visit(declarations, module, ty, clone, &mut HashSet::new())
}

impl Checker<'_> {
    fn is_standard_clone_trait(&self, name: &str) -> bool {
        // User declarations shadow builtin short names. Check the source
        // symbol before builtin path normalization, which intentionally uses
        // the builtin's short canonical name.
        if self
            .declaration_types
            .type_path_symbol(name, &self.module_path)
            .is_some()
        {
            return false;
        }
        let resolved = self
            .declaration_types
            .resolve(&Type::named(name), &self.module_path);
        matches!(resolved, Type::Named { name, .. }
            if crate::standard_library::builtin_trait_name(&name) == Some("Clone"))
    }

    pub(super) fn is_standard_clone_method(&self, owner: &Type) -> bool {
        let owner = self.declaration_types.resolve(
            &owner.substitute(&self.generic_assumptions),
            &self.module_path,
        );
        if self.declaration_types.has_field(&owner, "clone")
            || self.declaration_types.has_inherent_method(&owner, "clone")
        {
            return false;
        }
        if let Type::BoundVariable { bounds, .. } = &owner {
            let candidates = self
                .declaration_types
                .bound_member_candidates(bounds, &owner, "clone");
            return matches!(candidates.as_slice(), [(Type::Named { name, .. }, _)]
                if self.is_standard_clone_trait(name));
        }
        if !matches!(&owner, Type::Named { name, .. } if self.declaration_types.is_declared_type(name))
            && let Some(member) = crate::standard_library::builtin_member_for_type(&owner, "clone")
        {
            return member.trait_name.is_some_and(|trait_name| {
                crate::standard_library::builtin_trait_name(trait_name) == Some("Clone")
            });
        }
        self.declaration_types
            .member_candidates(&owner, "clone")
            .is_some_and(|candidates| {
                matches!(candidates.as_slice(), [(Type::Named { name, .. }, _)]
                    if self.is_standard_clone_trait(name))
            })
    }

    /// Clone's receiver is shared for both method calls and fully qualified calls.
    /// Resolve the trait through shared declarations, rather than matching a
    /// method spelling that may instead name an inherent or unrelated method.
    pub(super) fn check_shared_clone(
        &mut self,
        expression: &Expr,
        callee: &Expr,
        arguments: &[Expr],
    ) {
        let owner = match callee {
            Expr::Member { object, name, .. } if name == "clone" && arguments.is_empty() => {
                let mut owner = self.expression_types.get(object);
                while let Some(Type::Reference { inner, .. }) = owner {
                    owner = Some(inner);
                }
                owner.filter(|owner| self.is_standard_clone_method(owner))
            }
            Expr::Path { segments, .. } | Expr::GenericPath { segments, .. }
                if segments.len() >= 2
                    && segments.last().is_some_and(|name| name == "clone")
                    && arguments.len() == 1
                    && self.is_standard_clone_trait(&segments[..segments.len() - 1].join("::")) =>
            {
                match self.expression_types.get(&arguments[0]) {
                    Some(Type::Reference { inner, .. }) => Some(inner.as_ref()),
                    _ => None,
                }
            }
            Expr::QualifiedPath {
                trait_name, member, ..
            } if member == "clone"
                && arguments.len() == 1
                && self.is_standard_clone_trait(trait_name) =>
            {
                match self.expression_types.get(&arguments[0]) {
                    Some(Type::Reference { inner, .. }) => Some(inner.as_ref()),
                    _ => None,
                }
            }
            _ => None,
        };
        let owner = owner.cloned();
        if let Some(owner) = &owner {
            self.record_shared_clone(expression, owner);
        }
        if owner.as_ref().is_some_and(|owner| {
            clone_carries_mutable_reference(
                self.declaration_types,
                &self.module_path,
                &owner.substitute(&self.generic_assumptions),
            )
        }) {
            self.diagnostic(
                "cannot clone a mutable reference through a shared reference",
                expression.span(),
            );
        } else if self.deferred_owner.is_none()
            && let Some(owner) = &owner
            && contains_unresolved_type(
                self.declaration_types,
                &self.module_path,
                &owner.substitute(&self.generic_assumptions),
                true,
            )
        {
            let resolved = self.declaration_types.resolve(
                &owner.substitute(&self.generic_assumptions),
                &self.module_path,
            );
            self.diagnostic(
                format!(
                    "cannot verify shared reference permissions for unresolved type `{resolved}`"
                ),
                expression.span(),
            );
        }
    }

    // An owned aggregate may be immutable while one of its fields contains
    // an independent mutable reference. A shared reference on the path,
    // however, cannot be used to regain mutable access through such a field.
    pub(super) fn place_allows_mutation(&self, target: &Expr, root_mutable: bool) -> bool {
        fn access(checker: &Checker<'_>, expression: &Expr, root_mutable: bool) -> (bool, bool) {
            let (object, member_name) = match expression {
                Expr::Member { object, name, .. } => (object.as_ref(), Some(name.as_str())),
                Expr::Index { object, .. } => (object.as_ref(), None),
                Expr::Unary {
                    operator: UnaryOp::Dereference,
                    operand,
                    ..
                } => (operand.as_ref(), None),
                _ => return (root_mutable, false),
            };
            let (mut writable, mut shared) = access(checker, object, root_mutable);
            let mut ty = checker.expression_types.get(object).map(|ty| {
                checker.declaration_types.resolve(
                    &ty.substitute(&checker.generic_assumptions),
                    &checker.module_path,
                )
            });
            let mut visited = std::collections::HashSet::new();
            for _ in 0..32 {
                let Some(current) = ty else {
                    break;
                };
                if !visited.insert(current.to_string()) {
                    break;
                }
                if let Type::Reference { mutable, inner } = current {
                    if mutable {
                        writable = !shared;
                    } else {
                        writable = false;
                        shared = true;
                    }
                    if matches!(expression, Expr::Unary { .. }) {
                        break;
                    }
                    ty = Some(*inner);
                } else if member_name
                    .is_some_and(|name| checker.declaration_types.has_direct_field(&current, name))
                {
                    break;
                } else if let Some(inner) = checker.declaration_types.deref_target(&current) {
                    if !checker.declaration_types.implements_deref_mut(&current) {
                        writable = false;
                        shared = true;
                    } else if !writable {
                        shared = true;
                    }
                    if matches!(expression, Expr::Unary { .. }) {
                        break;
                    }
                    ty = Some(inner);
                } else {
                    break;
                }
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
        carries_mutable_reference(
            self.declaration_types,
            &self.module_path,
            &ty.substitute(&self.generic_assumptions),
        )
    }

    pub(super) fn check_shared_reference_extraction(&mut self, expression: &Expr) {
        self.record_shared_projection(expression);
        fn shared_path(checker: &Checker<'_>, expression: &Expr) -> bool {
            let (object, member_name) = match expression {
                Expr::Member { object, name, .. } => (object.as_ref(), Some(name.as_str())),
                Expr::Index { object, .. } => (object.as_ref(), None),
                Expr::Unary {
                    operator: UnaryOp::Dereference,
                    operand,
                    ..
                } => (operand.as_ref(), None),
                _ => return false,
            };
            let mut ty = checker.expression_types.get(object).map(|ty| {
                checker.declaration_types.resolve(
                    &ty.substitute(&checker.generic_assumptions),
                    &checker.module_path,
                )
            });
            let mut visited = std::collections::HashSet::new();
            for _ in 0..32 {
                let Some(current) = ty else {
                    break;
                };
                if !visited.insert(current.to_string()) {
                    break;
                }
                if let Type::Reference { mutable, inner } = current {
                    if !mutable {
                        return true;
                    }
                    // An explicit `*` follows exactly one reference. Member and
                    // index projections may automatically follow further layers.
                    if matches!(expression, Expr::Unary { .. }) {
                        break;
                    }
                    ty = Some(*inner);
                } else if member_name
                    .is_some_and(|name| checker.declaration_types.has_direct_field(&current, name))
                {
                    break;
                } else if let Some(inner) = checker.declaration_types.deref_target(&current) {
                    let root_mutable = place_root(object)
                        .and_then(|(root, _)| checker.lookup(&root))
                        .is_some_and(|binding| binding.mutable);
                    if !checker.declaration_types.implements_deref_mut(&current)
                        || !checker.place_allows_mutation(object, root_mutable)
                    {
                        return true;
                    }
                    if matches!(expression, Expr::Unary { .. }) {
                        break;
                    }
                    ty = Some(inner);
                } else {
                    break;
                }
            }
            shared_path(checker, object)
        }

        let Some(ty) = self.expression_types.get(expression) else {
            return;
        };
        let is_shared = shared_path(self, expression);
        if self.carries_mutable_reference(ty) && is_shared {
            self.diagnostic(
                "cannot extract a mutable reference through a shared reference",
                expression.span(),
            );
        } else if self.deferred_owner.is_none()
            && is_shared
            && contains_unresolved_type(
                self.declaration_types,
                &self.module_path,
                &ty.substitute(&self.generic_assumptions),
                false,
            )
        {
            // When a member lookup on a resolved nominal type fails, type
            // inference already reports the missing member at the field token.
            let missing_member_on_resolved_owner = matches!(ty, Type::Unknown)
                && matches!(expression, Expr::Member { object, .. }
                if self.expression_types.get(object).is_some_and(|owner| {
                    let mut current = self.declaration_types.resolve(
                        &owner.substitute(&self.generic_assumptions),
                        &self.module_path,
                    );
                    while let Type::Reference { inner, .. } = current {
                        current = *inner;
                    }
                    !is_unresolved_root_type(self.declaration_types, &current)
                }));
            if !missing_member_on_resolved_owner {
                let resolved = self
                    .declaration_types
                    .resolve(&ty.substitute(&self.generic_assumptions), &self.module_path);
                self.diagnostic(
                    format!(
                        "cannot verify shared reference permissions for unresolved type `{resolved}`"
                    ),
                    expression.span(),
                );
            }
        }
    }
}
