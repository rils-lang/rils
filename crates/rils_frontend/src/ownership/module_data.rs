//! Ownership of constants and per-instance statics, including their aliases and projections.
use super::*;

impl Checker<'_> {
    pub(super) fn data_place(
        &self,
        expr: &Expr,
    ) -> Option<(&str, &crate::constant_data::DataItem)> {
        let path = match expr {
            Expr::Path { segments, .. } => segments.join("::"),
            Expr::Variable { name, .. }
                if self.lookup(name).is_none_or(|binding| binding.module_data) =>
            {
                name.clone()
            }
            Expr::Member { object, .. } | Expr::Index { object, .. } => {
                return self.data_place(object);
            }
            _ => return None,
        };
        self.declaration_types.data_path(&path, &self.module_path)
    }

    pub(super) fn check_data_move(&mut self, expr: &Expr) -> bool {
        let Some((path, item)) = self.data_place(expr) else {
            return false;
        };
        if matches!(item.kind, crate::ast::BindingKind::Static(_))
            && !self.is_copy(self.expression_types.get(expr).unwrap_or(&item.ty))
        {
            self.diagnostic(
                format!("cannot move a non-Copy value out of static `{path}`"),
                expr.span(),
            );
        }
        true
    }

    pub(super) fn borrow_data(
        &mut self,
        target: &Expr,
        mutable: bool,
        span: Span,
        context_expr: Option<&Expr>,
    ) -> Option<ExpressionValue> {
        if let Some((path, item)) = self.data_place(target) {
            let path_name = path.to_owned();
            if mutable && !item.mutable {
                self.diagnostic(
                    format!("cannot mutably reference immutable data `{path_name}`"),
                    span,
                );
            }
            let place = self
                .place_path(target)
                .unwrap_or_else(|| PlacePath::static_root(path_name));
            let access = if mutable {
                AccessKind::BorrowMut
            } else {
                AccessKind::BorrowShared
            };
            self.comparison_indices(target);
            self.check_access(&place, access, context_expr.or(Some(target)), span);
            let region = self.scopes.last().unwrap().region;
            let loan_id = self.alloc_loan(place, mutable, region);
            let loans = vec![loan_id];
            self.push_in_flight(&loans);
            return Some(ExpressionValue {
                reference_region: Some(region),
                loans,
            });
        }
        None
    }

    pub(super) fn assign_data(
        &mut self,
        target: &Expr,
        reference_region: Option<RegionId>,
        span: Span,
    ) -> bool {
        if let Some((path, item)) = self.data_place(target) {
            let path_name = path.to_owned();
            if !item.mutable {
                self.diagnostic(
                    format!("cannot assign to immutable data `{path_name}`"),
                    span,
                );
            }
            if reference_region.is_some() {
                self.diagnostic("references cannot be stored in static data", span);
            }
            let place = self
                .place_path(target)
                .unwrap_or_else(|| PlacePath::static_root(path_name));
            self.check_access(&place, AccessKind::Write, Some(target), span);
            self.comparison_indices(target);
            return true;
        }
        false
    }
}
