//! Lowering for match guards, or-patterns, and `@` / rest pattern arms.

use std::collections::HashMap;

use crate::{
    hir::{HirMatchArm, HirPattern},
    mir::{BlockId, Builder, LocalId, MirInstruction, MirTerminator, ResultTarget, ScopeCleanup},
    source::Span,
    types::Type,
};

use super::needs_probe;

pub(super) fn contains_binding_or(pattern: &HirPattern) -> bool {
    match pattern {
        HirPattern::Or(_) => pattern.has_binding(),
        HirPattern::At { pattern, .. } => contains_binding_or(pattern),
        HirPattern::Tuple { prefix, suffix, .. } | HirPattern::Array { prefix, suffix, .. } => {
            prefix.iter().chain(suffix).any(contains_binding_or)
        }
        HirPattern::Variant {
            fields: Some(fields),
            ..
        } => fields.iter().any(contains_binding_or),
        HirPattern::Record { fields, .. } => fields.iter().any(|(_, p)| contains_binding_or(p)),
        _ => false,
    }
}

/// Expands `Or` patterns that carry variable bindings into sequential alternatives
/// while keeping binding-free `Or` nodes intact for direct probing.
pub(super) fn expand_binding_ors(pattern: &HirPattern) -> Vec<HirPattern> {
    if !pattern.has_binding() {
        return vec![pattern.clone()];
    }
    match pattern {
        HirPattern::Wildcard | HirPattern::Binding(_) | HirPattern::Literal(_) => {
            vec![pattern.clone()]
        }
        HirPattern::Or(alternatives) => alternatives.iter().flat_map(expand_binding_ors).collect(),
        HirPattern::At { binding, pattern } => expand_binding_ors(pattern)
            .into_iter()
            .map(|inner| HirPattern::At {
                binding: *binding,
                pattern: Box::new(inner),
            })
            .collect(),
        HirPattern::Tuple {
            prefix,
            suffix,
            has_rest,
        } => {
            let prefix_sets = expand_list(prefix);
            let suffix_sets = expand_list(suffix);
            let mut out = Vec::with_capacity(prefix_sets.len() * suffix_sets.len());
            for p in &prefix_sets {
                for s in &suffix_sets {
                    out.push(HirPattern::Tuple {
                        prefix: p.clone(),
                        suffix: s.clone(),
                        has_rest: *has_rest,
                    });
                }
            }
            out
        }
        HirPattern::Array {
            prefix,
            suffix,
            has_rest,
        } => {
            let prefix_sets = expand_list(prefix);
            let suffix_sets = expand_list(suffix);
            let mut out = Vec::with_capacity(prefix_sets.len() * suffix_sets.len());
            for p in &prefix_sets {
                for s in &suffix_sets {
                    out.push(HirPattern::Array {
                        prefix: p.clone(),
                        suffix: s.clone(),
                        has_rest: *has_rest,
                    });
                }
            }
            out
        }
        HirPattern::Variant {
            id,
            fields: Some(fields),
        } => expand_list(fields)
            .into_iter()
            .map(|expanded| HirPattern::Variant {
                id: id.clone(),
                fields: Some(expanded),
            })
            .collect(),
        HirPattern::Variant { id, fields: None } => vec![HirPattern::Variant {
            id: id.clone(),
            fields: None,
        }],
        HirPattern::Record {
            owner,
            variant,
            fields,
        } => {
            let children: Vec<_> = fields.iter().map(|(_, p)| p.clone()).collect();
            expand_list(&children)
                .into_iter()
                .map(|expanded| HirPattern::Record {
                    owner: *owner,
                    variant: *variant,
                    fields: fields
                        .iter()
                        .map(|(index, _)| *index)
                        .zip(expanded)
                        .collect(),
                })
                .collect()
        }
    }
}

fn expand_list(items: &[HirPattern]) -> Vec<Vec<HirPattern>> {
    let mut rows = vec![Vec::with_capacity(items.len())];
    for item in items {
        let alts = expand_binding_ors(item);
        if alts.len() == 1 {
            let only = alts.into_iter().next().unwrap();
            for row in &mut rows {
                row.push(only.clone());
            }
        } else {
            let mut next = Vec::with_capacity(rows.len() * alts.len());
            for row in &rows {
                for alt in &alts {
                    let mut copy = row.clone();
                    copy.push(alt.clone());
                    next.push(copy);
                }
            }
            rows = next;
        }
    }
    rows
}

impl Builder<'_> {
    /// Lowers an arm with a match guard and/or binding-carrying `Or` alternatives,
    /// sharing a single arm body block across all alternatives while ensuring failed
    /// guards never move owned values out of `scrutinee_local`.
    #[allow(
        clippy::too_many_arguments,
        reason = "general arm lowering coordinates scrutinee storage, guard/or alternatives, result target, and join block"
    )]
    pub(super) fn emit_general_arm(
        &mut self,
        scrutinee_local: LocalId,
        scrutinee_type: &Type,
        arm: &HirMatchArm,
        target: ResultTarget,
        join_block: BlockId,
    ) -> Result<(), crate::CompileError> {
        let alts = expand_binding_ors(&arm.pattern);
        let guard_alts = arm.guard.as_ref().map(|g| expand_binding_ors(&g.pattern));
        let arm_body_block = self.block();
        let arm_next_block = self.block();
        let mut any_entered_body = false;

        for (alt_idx, alt) in alts.iter().enumerate() {
            let is_last = alt_idx + 1 == alts.len();
            let alt_next_block = if is_last {
                arm_next_block
            } else {
                self.block()
            };

            let probe_fail_block = self.block();
            let mut probe_temps = Vec::new();
            let mut reusable = HashMap::new();
            let (root_probe_reg, root_inner_ty) =
                self.emit_probe_root(scrutinee_local, scrutinee_type, &mut probe_temps, arm.span);
            let (root_reg, root_ty) =
                self.follow_probe_refs(root_probe_reg, root_inner_ty, &mut probe_temps, arm.span);
            if needs_probe(alt) {
                self.emit_probe(
                    root_reg,
                    root_ty,
                    alt,
                    probe_fail_block,
                    &mut probe_temps,
                    &mut reusable,
                    arm.span,
                );
            }

            if let Some(guard) = &arm.guard {
                let guard_alt = &guard_alts.as_ref().expect("guard alts align")[alt_idx];
                let mut guard_bind_temps = Vec::new();
                let mut probe_temps_dropped = false;
                let empty = HashMap::new();

                if guard_alt.has_binding() {
                    if guard.guard_refs {
                        // Owned scrutinee: guard locals hold `&Field` projected via shared borrow.
                        self.emit_bind(
                            root_reg,
                            root_ty,
                            Some(false),
                            true,
                            guard_alt,
                            &empty,
                            &mut guard_bind_temps,
                            guard.span,
                        );
                    } else if matches!(scrutinee_type, Type::Reference { mutable: false, .. }) {
                        // Shared-reference scrutinee: reuse `root_probe_reg: &Inner`.
                        self.emit_bind(
                            root_probe_reg,
                            scrutinee_type,
                            None,
                            false,
                            guard_alt,
                            &empty,
                            &mut guard_bind_temps,
                            guard.span,
                        );
                    } else {
                        // Mutable-reference scrutinee: drop read probe borrows, then borrow
                        // `scrutinee_local` without moving it so failed guards keep it intact.
                        self.drop_registers(&probe_temps, guard.span);
                        probe_temps_dropped = true;
                        let slot_ref = self.register_typed(Type::Reference {
                            mutable: true,
                            inner: Box::new(scrutinee_type.clone()),
                        });
                        self.emit(
                            MirInstruction::BorrowLocal {
                                destination: slot_ref,
                                local: scrutinee_local,
                                mutable: true,
                            },
                            guard.span,
                        );
                        guard_bind_temps.push(slot_ref);
                        let mut_root = self.register_typed(scrutinee_type.clone());
                        self.emit(
                            MirInstruction::FollowReference {
                                destination: mut_root,
                                source: slot_ref,
                            },
                            guard.span,
                        );
                        guard_bind_temps.push(mut_root);
                        self.emit_bind(
                            mut_root,
                            scrutinee_type,
                            None,
                            false,
                            guard_alt,
                            &empty,
                            &mut guard_bind_temps,
                            guard.span,
                        );
                    }
                }

                // Register cleanups so early return/break/`?` inside the guard drops guard locals & borrows.
                let mut guard_cleanups = Vec::new();
                if !probe_temps_dropped {
                    guard_cleanups.extend(
                        probe_temps
                            .iter()
                            .rev()
                            .copied()
                            .map(ScopeCleanup::Register),
                    );
                }
                guard_cleanups.extend(
                    guard_bind_temps
                        .iter()
                        .rev()
                        .copied()
                        .map(ScopeCleanup::Register),
                );
                guard_cleanups.extend(
                    guard
                        .guard_locals
                        .iter()
                        .rev()
                        .copied()
                        .map(ScopeCleanup::Local),
                );
                self.scope_cleanups.push(guard_cleanups);

                let cond_reg = self.expression(&guard.condition)?;
                self.scope_cleanups.pop();

                for &local in guard.guard_locals.iter().rev() {
                    self.emit(MirInstruction::DropLocal { local }, guard.span);
                }
                self.drop_registers(&guard_bind_temps, guard.span);
                if !probe_temps_dropped {
                    self.drop_registers(&probe_temps, guard.span);
                }

                let guard_pass_block = self.block();
                self.terminate(
                    MirTerminator::Branch {
                        condition: cond_reg,
                        then_block: guard_pass_block,
                        else_block: alt_next_block,
                    },
                    guard.span,
                );
                self.current = guard_pass_block;
                self.emit_alt_final_bind(scrutinee_local, scrutinee_type, alt, arm.span);
                self.terminate(MirTerminator::Goto(arm_body_block), arm.span);
                any_entered_body = true;
            } else {
                self.drop_registers(&probe_temps, arm.span);
                self.emit_alt_final_bind(scrutinee_local, scrutinee_type, alt, arm.span);
                self.terminate(MirTerminator::Goto(arm_body_block), arm.span);
                any_entered_body = true;
            }

            self.current = probe_fail_block;
            self.drop_registers(&probe_temps, arm.span);
            self.terminate(MirTerminator::Goto(alt_next_block), arm.span);

            if !is_last {
                self.current = alt_next_block;
            }
        }

        self.current = arm_body_block;
        if any_entered_body {
            self.expression_into(&arm.expression, target)?;
            self.terminate(MirTerminator::Goto(join_block), arm.span);
        }
        self.current = arm_next_block;
        Ok(())
    }

    fn emit_alt_final_bind(
        &mut self,
        scrutinee_local: LocalId,
        scrutinee_type: &Type,
        alt: &HirPattern,
        span: Span,
    ) {
        if !alt.has_binding() {
            return;
        }
        let mut bind_temps = Vec::new();
        let root_bind_reg = self.register_typed(scrutinee_type.clone());
        self.emit(
            MirInstruction::TakeLocal {
                destination: root_bind_reg,
                local: scrutinee_local,
            },
            span,
        );
        bind_temps.push(root_bind_reg);
        let empty = HashMap::new();
        self.emit_bind(
            root_bind_reg,
            scrutinee_type,
            None,
            false,
            alt,
            &empty,
            &mut bind_temps,
            span,
        );
        self.drop_registers(&bind_temps, span);
    }
}
