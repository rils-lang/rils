use super::*;

impl Checker<'_> {
    pub(super) fn push_scope(&mut self) {
        let parent = self.scopes.last().expect("scope exists").region;
        self.scopes.push(Scope {
            region: self.regions.child(parent),
            bindings: HashMap::new(),
            shadowed: Vec::new(),
            captured_by_function: false,
        });
    }

    pub(super) fn pop_scope(&mut self) {
        self.scopes.pop();
    }

    pub(super) fn alloc_loan(
        &mut self,
        place: PlacePath,
        mutable: bool,
        _region: RegionId,
    ) -> LoanId {
        let id = LoanId(self.loans.len() as u32);
        self.loans.push(Loan { place, mutable });
        id
    }

    pub(super) fn push_in_flight(&mut self, loans: &[LoanId]) {
        self.in_flight_loans.extend_from_slice(loans);
    }

    pub(super) fn remove_in_flight(&mut self, loans: &[LoanId]) {
        for loan in loans {
            if let Some(pos) = self.in_flight_loans.iter().rposition(|id| id == loan) {
                self.in_flight_loans.swap_remove(pos);
            }
        }
    }

    pub(super) fn discard(&mut self, value: ExpressionValue) {
        self.remove_in_flight(&value.loans);
    }

    /// Checks whether any active loan (in-flight or held by a live binding) conflicts with `access`
    /// on `target`. Emits a diagnostic and returns `true` on the first conflict found.
    pub(super) fn check_access(
        &mut self,
        target: &PlacePath,
        access: AccessKind,
        context_expr: Option<&Expr>,
        span: Span,
    ) -> bool {
        let live_set = context_expr
            .and_then(|expr| self.expression_types.id(expr))
            .and_then(|id| self.liveness.live_at_expr.get(&id));

        let mut conflict: Option<LoanId> = None;
        for &loan_id in &self.in_flight_loans {
            let loan = &self.loans[loan_id.0 as usize];
            if loan_conflicts_with(loan, target, access) {
                conflict = Some(loan_id);
                break;
            }
        }
        if conflict.is_none() {
            'outer: for scope in &self.scopes {
                for (name, binding) in scope.all_bindings() {
                    if binding.loans.is_empty() || binding.early_dropped || binding.moved {
                        continue;
                    }
                    let binding_active = !(is_early_droppable_ref_type(&binding.ty)
                        || !binding.loans.is_empty()
                        || binding.reference_region.is_some())
                        || live_set
                            .is_none_or(|live| live.contains(&(binding.span, name.to_owned())));
                    if !binding_active {
                        continue;
                    }
                    for &loan_id in &binding.loans {
                        let loan = &self.loans[loan_id.0 as usize];
                        if loan_conflicts_with(loan, target, access) {
                            conflict = Some(loan_id);
                            break 'outer;
                        }
                    }
                }
            }
        }
        if let Some(loan_id) = conflict {
            let loan = &self.loans[loan_id.0 as usize];
            let msg = conflict_message(loan, target, access);
            self.diagnostic(msg, span);
            return true;
        }
        false
    }

    /// Releases pure reference-holding bindings that are no longer live after `stmt_span`,
    /// recording early drops so MIR/VM and Interpreter drop their runtime leases in lockstep.
    pub(super) fn release_dead_bindings_after(&mut self, stmt_span: Span) {
        if self.liveness.duplicate_stmt_spans.contains(&stmt_span) {
            return;
        }
        let Some(live_after) = self.liveness.live_after_stmt.get(&stmt_span) else {
            return;
        };
        let mut keep: HashSet<(Span, String)> = HashSet::new();
        for &loan_id in &self.in_flight_loans {
            if let loans::PlaceRoot::Local { span, name } =
                &self.loans[loan_id.0 as usize].place.root
            {
                keep.insert((*span, name.clone()));
            }
        }
        let is_early_drop_candidate = |name: &str, binding: &Binding| {
            !name.starts_with("#rils_")
                && !binding.early_dropped
                && !binding.moved
                && !binding.module_data
                && (binding.reference_region.is_some() || !binding.loans.is_empty())
        };
        for scope in &self.scopes {
            for (name, binding) in scope.all_bindings() {
                if binding.early_dropped || binding.moved || binding.module_data {
                    continue;
                }
                let key = (binding.span, name.to_owned());
                if !is_early_drop_candidate(name, binding) || live_after.contains(&key) {
                    keep.insert(key);
                }
            }
        }
        // Transitively keep any binding that is still borrowed by a live binding
        // (e.g. `let r = &x; let rr = &r; use(rr);` must not early-drop `r` while `rr` is live).
        loop {
            let before = keep.len();
            for scope in &self.scopes {
                for (name, binding) in scope.all_bindings() {
                    let key = (binding.span, name.to_owned());
                    if binding.early_dropped || binding.moved || !keep.contains(&key) {
                        continue;
                    }
                    for &loan_id in &binding.loans {
                        if let loans::PlaceRoot::Local { span, name } =
                            &self.loans[loan_id.0 as usize].place.root
                        {
                            keep.insert((*span, name.clone()));
                        }
                    }
                }
            }
            if keep.len() == before {
                break;
            }
        }
        let keep_spans: HashSet<Span> = keep.iter().map(|(span, _)| *span).collect();
        let mut dropped = Vec::new();
        for scope in &mut self.scopes {
            for (name, binding) in scope.all_bindings_mut() {
                if !is_early_drop_candidate(name, binding) {
                    continue;
                }
                if !keep.contains(&(binding.span, name.to_owned()))
                    && !keep_spans.contains(&binding.span)
                {
                    binding.early_dropped = true;
                    binding.loans.clear();
                    dropped.push(binding.span);
                }
            }
        }
        if !dropped.is_empty() {
            // Drop in reverse declaration order so inner/later borrowers release before targets.
            dropped.sort_by_key(|a| std::cmp::Reverse(a.start));
            let entry = self.early_drops.entry(stmt_span).or_default();
            for span in dropped {
                if !entry.contains(&span) {
                    entry.push(span);
                }
            }
        }
    }

    pub(super) fn has_visible_local_reference(&self) -> bool {
        if !self.in_flight_loans.is_empty() {
            return true;
        }
        self.scopes.iter().any(|scope| {
            scope.all_bindings().any(|(_, binding)| {
                !binding.early_dropped && !binding.moved && binding.reference_region.is_some()
            })
        })
    }

    pub(super) fn lookup(&self, name: &str) -> Option<&Binding> {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.bindings.get(name))
    }

    pub(super) fn lookup_mut(&mut self, name: &str) -> Option<&mut Binding> {
        self.scopes
            .iter_mut()
            .rev()
            .find_map(|scope| scope.bindings.get_mut(name))
    }

    pub(super) fn binding_scope(&self, name: &str) -> Option<usize> {
        self.scopes
            .iter()
            .rposition(|scope| scope.bindings.contains_key(name))
    }

    pub(super) fn diagnostic(&mut self, message: impl Into<String>, span: Span) {
        let diagnostic = AnalysisDiagnostic::error(message, span);
        if !self.generic_assumptions.is_empty() {
            self.generic_diagnostics.push(diagnostic.clone());
        }
        self.diagnostics.push(diagnostic);
    }

    pub(super) fn snapshot(&self) -> Snapshot {
        (self.scopes.clone(), self.in_flight_loans.clone())
    }

    pub(super) fn restore(&mut self, snapshot: Snapshot) {
        self.scopes = snapshot.0;
        self.in_flight_loans = snapshot.1;
    }

    pub(super) fn merge_moved(&mut self, states: &[Snapshot]) {
        if states.is_empty() {
            return;
        }
        for scope_index in 0..self.scopes.len() {
            let names = self.scopes[scope_index]
                .bindings
                .keys()
                .cloned()
                .collect::<Vec<_>>();
            for name in names {
                let moved = states.iter().all(|(scopes, _)| {
                    scopes
                        .get(scope_index)
                        .and_then(|scope| scope.bindings.get(&name))
                        .is_some_and(|binding| binding.moved)
                });
                if moved && let Some(binding) = self.scopes[scope_index].bindings.get_mut(&name) {
                    binding.moved = true;
                }
                let moved_places = states
                    .iter()
                    .filter_map(|(scopes, _)| {
                        scopes
                            .get(scope_index)
                            .and_then(|scope| scope.bindings.get(&name))
                            .map(|binding| binding.moved_places.clone())
                    })
                    .reduce(|left, right| left.intersection(&right).cloned().collect())
                    .unwrap_or_default();
                if let Some(binding) = self.scopes[scope_index].bindings.get_mut(&name) {
                    binding.moved_places.extend(moved_places);
                }
            }
        }
    }

    /// Unions loans held by outer bindings across merged branch/loop states.
    /// Returns `true` if any existing binding gained a loan it did not previously hold.
    pub(super) fn merge_binding_loans(&mut self, states: &[Snapshot]) -> bool {
        let mut changed = false;
        for scope_index in 0..self.scopes.len() {
            let names = self.scopes[scope_index]
                .bindings
                .keys()
                .cloned()
                .collect::<Vec<_>>();
            for name in names {
                let mut extra = Vec::new();
                let mut any_not_early_dropped = false;
                let mut merged_region = self.scopes[scope_index]
                    .bindings
                    .get(&name)
                    .and_then(|binding| binding.reference_region);
                for (scopes, _) in states {
                    if let Some(candidate) = scopes
                        .get(scope_index)
                        .and_then(|scope| scope.bindings.get(&name))
                    {
                        if !candidate.early_dropped {
                            any_not_early_dropped = true;
                        }
                        extra.extend_from_slice(&candidate.loans);
                        if let Some(region) = candidate.reference_region {
                            merged_region = Some(match merged_region {
                                None => region,
                                Some(existing) => self.shorter_region(existing, region),
                            });
                        }
                    }
                }
                if let Some(binding) = self.scopes[scope_index].bindings.get_mut(&name) {
                    let before = binding.loans.len();
                    extend_unique_loans(&mut binding.loans, extra);
                    if binding.loans.len() > before || binding.reference_region != merged_region {
                        changed = true;
                    }
                    binding.reference_region = merged_region;
                    if any_not_early_dropped {
                        binding.early_dropped = false;
                    }
                }
            }
        }
        changed
    }

    pub(super) fn merge_captured_scopes(&mut self, states: &[Snapshot]) {
        for (index, scope) in self.scopes.iter_mut().enumerate() {
            scope.captured_by_function |= states.iter().any(|(scopes, _)| {
                scopes.get(index).is_some_and(|candidate| {
                    candidate.region == scope.region && candidate.captured_by_function
                })
            });
        }
    }
}
