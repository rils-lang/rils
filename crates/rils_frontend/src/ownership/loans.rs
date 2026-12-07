//! Structured place paths and Rust-style exclusive-mutable borrow conflict rules.

use std::collections::HashSet;

use crate::{
    ast::{Expr, UnaryOp},
    source::Span,
    types::Type,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct LoanId(pub(super) u32);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum PlaceRoot {
    /// Local binding identified uniquely by its declaration `Span` (immune to shadowing).
    Local { span: Span, name: String },
    /// Module-level `const` or `static` identified by canonical path.
    Static(String),
}

impl PlaceRoot {
    pub(super) fn display_name(&self) -> &str {
        match self {
            Self::Local { name, .. } | Self::Static(name) => name,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum PlaceElem {
    Deref,
    DerefTrait,
    Field(String),
    Index,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct PlacePath {
    pub(super) root: PlaceRoot,
    pub(super) elems: Vec<PlaceElem>,
}

impl PlacePath {
    pub(super) fn local(span: Span, name: impl Into<String>) -> Self {
        Self {
            root: PlaceRoot::Local {
                span,
                name: name.into(),
            },
            elems: Vec::new(),
        }
    }

    pub(super) fn static_root(path: impl Into<String>) -> Self {
        Self {
            root: PlaceRoot::Static(path.into()),
            elems: Vec::new(),
        }
    }

    pub(super) fn is_interior(&self) -> bool {
        self.elems
            .iter()
            .any(|elem| matches!(elem, PlaceElem::Field(_) | PlaceElem::Index))
    }

    pub(super) fn starts_with_deref(&self) -> bool {
        matches!(self.elems.first(), Some(PlaceElem::Deref))
    }

    pub(super) fn display(&self) -> String {
        let mut out = self.root.display_name().to_owned();
        for elem in &self.elems {
            match elem {
                PlaceElem::Deref | PlaceElem::DerefTrait => out = format!("*{out}"),
                PlaceElem::Field(name) => {
                    out.push('.');
                    out.push_str(name);
                }
                PlaceElem::Index => out.push_str("[_]"),
            }
        }
        out
    }
}

#[derive(Clone, Debug)]
pub(super) struct Loan {
    pub(super) place: PlacePath,
    pub(super) mutable: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AccessKind {
    Read,
    Write,
    Move,
    BorrowShared,
    BorrowMut,
}

/// Returns `true` iff two place paths may alias the same memory location.
///
/// Disjoint struct/tuple fields (`Field(a)` vs `Field(b)`) do NOT conflict.
/// Indexing (`Index` vs `Index`) conservatively conflicts on the same container.
pub(super) fn places_conflict(left: &PlacePath, right: &PlacePath) -> bool {
    if left.root != right.root {
        return false;
    }
    for (a, b) in left.elems.iter().zip(&right.elems) {
        match (a, b) {
            (PlaceElem::Field(f1), PlaceElem::Field(f2)) => {
                if f1 != f2 {
                    return false;
                }
            }
            (PlaceElem::Index, PlaceElem::Index) => return true,
            (PlaceElem::DerefTrait, PlaceElem::DerefTrait) => return true,
            (PlaceElem::Deref, PlaceElem::Deref) => {}
            _ => return true,
        }
    }
    // Identical or one is a prefix of the other (whole vs field/element/deref).
    true
}

/// Returns `true` iff an active `loan` blocks `access` on `target`.
pub(super) fn loan_conflicts_with(loan: &Loan, target: &PlacePath, access: AccessKind) -> bool {
    if !places_conflict(&loan.place, target) {
        return false;
    }
    match access {
        AccessKind::Read | AccessKind::BorrowShared => loan.mutable,
        AccessKind::Write | AccessKind::Move | AccessKind::BorrowMut => true,
    }
}

/// Formats a clear diagnostic message when `loan` conflicts with `access` on `target`.
pub(super) fn conflict_message(loan: &Loan, target: &PlacePath, access: AccessKind) -> String {
    let place = target.display();
    match (access, loan.mutable) {
        (AccessKind::Read, true) => {
            format!("cannot use `{place}` because it is mutably borrowed")
        }
        (AccessKind::BorrowShared, true) => {
            format!("cannot borrow `{place}` as immutable because it is also borrowed as mutable")
        }
        (AccessKind::BorrowMut, true) => {
            format!("cannot borrow `{place}` as mutable more than once at a time")
        }
        (AccessKind::BorrowMut, false) => {
            format!("cannot borrow `{place}` as mutable because it is also borrowed as immutable")
        }
        (AccessKind::Write, _) => {
            if target.elems.is_empty() && loan.place.is_interior() {
                format!("cannot replace `{place}` while one of its fields is referenced")
            } else {
                format!("cannot assign to `{place}` because it is borrowed")
            }
        }
        (AccessKind::Move, _) => {
            format!("cannot move `{place}` while it is referenced")
        }
        (AccessKind::Read | AccessKind::BorrowShared, false) => {
            unreachable!("shared loans do not conflict with shared reads or borrows")
        }
    }
}

/// Builds a `PlacePath` for a place expression, inserting explicit `PlaceElem::Deref` steps
/// both for unary `*` and for implicit auto-deref through reference-typed receivers on `.field` / `[i]`.
pub(super) fn build_place_path<'t, F, G>(
    expression: &Expr,
    mut lookup_local: F,
    mut lookup_static: G,
    expr_type: &dyn Fn(&Expr) -> Option<&'t Type>,
    deref_target: &dyn Fn(&Type) -> Option<Type>,
    has_direct_field: &dyn Fn(&Type, &str) -> bool,
) -> Option<PlacePath>
where
    F: FnMut(&str) -> Option<(Span, &'t Type)>,
    G: FnMut(&Expr) -> Option<String>,
{
    fn walk<'t>(
        expression: &Expr,
        elems: &mut Vec<PlaceElem>,
        lookup_local: &mut dyn FnMut(&str) -> Option<(Span, &'t Type)>,
        lookup_static: &mut dyn FnMut(&Expr) -> Option<String>,
        expr_type: &dyn Fn(&Expr) -> Option<&'t Type>,
        deref_target: &dyn Fn(&Type) -> Option<Type>,
        has_direct_field: &dyn Fn(&Type, &str) -> bool,
    ) -> Option<PlaceRoot> {
        match expression {
            Expr::Variable { name, .. } => {
                if let Some((span, _)) = lookup_local(name) {
                    return Some(PlaceRoot::Local {
                        span,
                        name: name.clone(),
                    });
                }
                lookup_static(expression).map(PlaceRoot::Static)
            }
            Expr::Path { .. } => lookup_static(expression).map(PlaceRoot::Static),
            Expr::Unary {
                operator: UnaryOp::Dereference,
                operand,
                ..
            } => {
                let root = walk(
                    operand,
                    elems,
                    lookup_local,
                    lookup_static,
                    expr_type,
                    deref_target,
                    has_direct_field,
                )?;
                let operand_ty = expr_type(operand).or_else(|| match operand.as_ref() {
                    Expr::Variable { name, .. } => lookup_local(name).map(|(_, ty)| ty),
                    _ => None,
                });
                if matches!(operand_ty, Some(Type::Reference { .. })) || operand_ty.is_none() {
                    elems.push(PlaceElem::Deref);
                } else {
                    elems.push(PlaceElem::DerefTrait);
                }
                Some(root)
            }
            Expr::Member { object, name, .. } => {
                let root = walk(
                    object,
                    elems,
                    lookup_local,
                    lookup_static,
                    expr_type,
                    deref_target,
                    has_direct_field,
                )?;
                push_auto_derefs(
                    object,
                    Some(name.as_str()),
                    elems,
                    lookup_local,
                    expr_type,
                    deref_target,
                    has_direct_field,
                );
                elems.push(PlaceElem::Field(name.clone()));
                Some(root)
            }
            Expr::Index { object, .. } => {
                let root = walk(
                    object,
                    elems,
                    lookup_local,
                    lookup_static,
                    expr_type,
                    deref_target,
                    has_direct_field,
                )?;
                push_auto_derefs(
                    object,
                    None,
                    elems,
                    lookup_local,
                    expr_type,
                    deref_target,
                    has_direct_field,
                );
                elems.push(PlaceElem::Index);
                Some(root)
            }
            _ => None,
        }
    }

    fn push_auto_derefs<'t>(
        object: &Expr,
        field_name: Option<&str>,
        elems: &mut Vec<PlaceElem>,
        lookup_local: &mut dyn FnMut(&str) -> Option<(Span, &'t Type)>,
        expr_type: &dyn Fn(&Expr) -> Option<&'t Type>,
        deref_target: &dyn Fn(&Type) -> Option<Type>,
        has_direct_field: &dyn Fn(&Type, &str) -> bool,
    ) {
        let mut ty = expr_type(object).cloned();
        if ty.is_none()
            && let Expr::Variable { name, .. } = object
            && let Some((_, binding_ty)) = lookup_local(name)
        {
            ty = Some(binding_ty.clone());
        }
        let mut visited = HashSet::new();
        for _ in 0..32 {
            let Some(current) = ty else {
                break;
            };
            if !visited.insert(current.to_string()) {
                break;
            }
            if let Type::Reference { inner, .. } = current {
                elems.push(PlaceElem::Deref);
                ty = Some(*inner);
            } else if field_name.is_some_and(|name| has_direct_field(&current, name)) {
                break;
            } else if let Some(target) = deref_target(&current) {
                elems.push(PlaceElem::DerefTrait);
                ty = Some(target);
            } else {
                break;
            }
        }
    }

    let mut elems = Vec::new();
    let root = walk(
        expression,
        &mut elems,
        &mut lookup_local,
        &mut lookup_static,
        expr_type,
        deref_target,
        has_direct_field,
    )?;
    Some(PlacePath { root, elems })
}

/// Returns `true` when a binding of type `ty` carries references (directly or inside any
/// aggregate/container) and should be early-dropped at NLL last use to release runtime leases.
///
/// Rils has no user-defined `Drop` destructors with observable side effects, so releasing any
/// dead reference-carrying local (including structs, enums, `Option`, `Result`, tuples, arrays,
/// `Vec<&mut T>`, and borrowed iterators) matches Rust NLL + `#[may_dangle]` drop semantics.
pub(super) fn is_early_droppable_ref_type(ty: &Type) -> bool {
    match ty {
        Type::Reference { .. } => true,
        Type::Function { .. } => false,
        Type::Tuple(items) => items.iter().any(is_early_droppable_ref_type),
        Type::Array { element, .. }
        | Type::ArrayParameter { element, .. }
        | Type::Slice(element)
        | Type::Option(element) => is_early_droppable_ref_type(element),
        Type::Result(ok, err) => {
            is_early_droppable_ref_type(ok) || is_early_droppable_ref_type(err)
        }
        Type::Named { arguments, .. } => arguments.iter().any(is_early_droppable_ref_type),
        _ => false,
    }
}

/// Returns `true` if `ty` may hold a borrow lease even when `ty.contains_reference()` is false
/// (e.g. `Iter<char>` / `Iter<u8>` returned from `str::chars()` / `str::bytes()`).
pub(super) fn may_carry_borrow(ty: &Type) -> bool {
    match ty {
        Type::Reference { .. } => true,
        Type::Function { .. } => false,
        Type::Tuple(items) => items.iter().any(may_carry_borrow),
        Type::Array { element, .. }
        | Type::ArrayParameter { element, .. }
        | Type::Slice(element)
        | Type::Option(element) => may_carry_borrow(element),
        Type::Result(ok, err) => may_carry_borrow(ok) || may_carry_borrow(err),
        Type::Named { name, arguments } => {
            matches!(name.as_str(), "Iter" | "core::iter::Iter")
                || arguments.iter().any(may_carry_borrow)
        }
        _ => false,
    }
}

/// Deduplicates `LoanId`s while preserving insertion order.
pub(super) fn extend_unique_loans(dst: &mut Vec<LoanId>, src: impl IntoIterator<Item = LoanId>) {
    let mut seen: HashSet<LoanId> = dst.iter().copied().collect();
    for id in src {
        if seen.insert(id) {
            dst.push(id);
        }
    }
}
