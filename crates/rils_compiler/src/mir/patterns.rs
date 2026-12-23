//! Lower `match` patterns into explicit tag tests, multi-way switches, and field projections.
//!
//! Preserves Rils's two-phase pattern semantics:
//! 1. Probe phase: read-only checks of all tags and literals before moving any owned field.
//! 2. Bind phase: extract owned fields or borrow reference fields once the entire arm matches.
//!
//! Consecutive variant arms targeting the same enum share a single `ReadTag` and
//! multi-way `SwitchTag` (including one nested level for single-payload wrappers such as
//! `Option<Enum>` / `Result<Enum, E>`), and shared-reference scrutinees reuse projected
//! probe references during binding.

use std::collections::{BTreeMap, HashMap};

use crate::{
    ast::BinaryOp,
    hir::{
        FieldAccess, HirExpression, HirMatchArm, HirPattern, TypeId, instantiate_nominal_field_type,
    },
    source::Span,
    types::{IntegerType, Type},
};

use super::*;

mod guards_and_ors;
use guards_and_ors::{contains_binding_or, expand_binding_ors};

pub(super) fn needs_probe(pattern: &HirPattern) -> bool {
    match pattern {
        HirPattern::Wildcard | HirPattern::Binding(_) => false,
        HirPattern::At { pattern, .. } => needs_probe(pattern),
        _ => true,
    }
}

fn has_child_probes(pattern: &HirPattern) -> bool {
    match pattern {
        HirPattern::At { pattern, .. } => needs_probe(pattern),
        HirPattern::Or(alternatives) => alternatives.iter().any(needs_probe),
        HirPattern::Tuple { prefix, suffix, .. } | HirPattern::Array { prefix, suffix, .. } => {
            prefix.iter().chain(suffix).any(needs_probe)
        }
        HirPattern::Record { fields, .. } => fields.iter().any(|(_, child)| needs_probe(child)),
        HirPattern::Variant {
            fields: Some(children),
            ..
        } => children.iter().any(needs_probe),
        _ => false,
    }
}

fn variant_head_arm(arm: &HirMatchArm) -> Option<(TypeId, usize)> {
    if arm.guard.is_some() || contains_binding_or(&arm.pattern) {
        return None;
    }
    variant_head(&arm.pattern)
}

fn variant_head(pattern: &HirPattern) -> Option<(TypeId, usize)> {
    match pattern {
        HirPattern::Variant { id, .. } => Some((id.owner, id.index)),
        HirPattern::Record {
            owner,
            variant: Some(variant),
            ..
        } => Some((*owner, *variant)),
        _ => None,
    }
}

fn single_variant_child(
    pattern: &HirPattern,
) -> Option<(Option<rils_builtins::SumBranch>, &HirPattern)> {
    let HirPattern::Variant {
        id,
        fields: Some(children),
    } = pattern
    else {
        return None;
    };
    let [child] = children.as_slice() else {
        return None;
    };
    Some((id.native, child))
}

impl Builder<'_> {
    #[allow(
        clippy::too_many_arguments,
        reason = "destructuring let coordinates module slots, pattern, scrutinee, initializer, optional diverging else, and result target"
    )]
    pub(super) fn let_pattern_statement(
        &mut self,
        definitions: &[(LocalId, rils_frontend::DefId)],
        pattern: &HirPattern,
        scrutinee_type: &Type,
        initializer: &HirExpression,
        else_branch: Option<&[HirStatement]>,
        span: Span,
        target: ResultTarget,
    ) -> Result<(), CompileError> {
        let value_reg = self.expression(initializer)?;
        let value_reg = self.coerce_register(value_reg, scrutinee_type, span);

        let local_module_slots: HashMap<LocalId, usize> = definitions
            .iter()
            .filter_map(|&(local, def_id)| {
                self.module_slots
                    .get(&def_id)
                    .copied()
                    .map(|slot| (local, slot))
            })
            .collect();

        if matches!(pattern, HirPattern::Wildcard) {
            self.emit(
                MirInstruction::DropRegister {
                    register: value_reg,
                },
                span,
            );
            self.write_constant(target, &HirLiteral::Unit, span);
            return Ok(());
        }
        if let HirPattern::Binding(local) = pattern {
            let expected = self.local_types[*local].clone();
            let source = self.coerce_register(value_reg, &expected, span);
            self.emit(
                MirInstruction::InitLocal {
                    module_slot: local_module_slots.get(local).copied(),
                    local: *local,
                    source,
                },
                span,
            );
            self.write_constant(target, &HirLiteral::Unit, span);
            return Ok(());
        }

        let scrutinee_local = self.alloc_local(
            matches!(scrutinee_type, Type::Reference { mutable: true, .. }),
            scrutinee_type.clone(),
        );
        self.emit(
            MirInstruction::InitLocal {
                module_slot: None,
                local: scrutinee_local,
                source: value_reg,
            },
            span,
        );

        let alts = expand_binding_ors(pattern);
        let saved_slots =
            std::mem::replace(&mut self.pending_pattern_module_slots, local_module_slots);

        if else_branch.is_none() && alts.len() == 1 {
            let alt = &alts[0];
            if alt.has_binding() {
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
            self.pending_pattern_module_slots = saved_slots;
            self.emit(
                MirInstruction::DropLocal {
                    local: scrutinee_local,
                },
                span,
            );
            self.write_constant(target, &HirLiteral::Unit, span);
            return Ok(());
        }

        let done_block = self.block();
        let else_block = self.block();
        for (alt_idx, alt) in alts.iter().enumerate() {
            let next_block = if alt_idx + 1 == alts.len() {
                else_block
            } else {
                self.block()
            };
            let probe_fail_block = self.block();
            let mut probe_temps = Vec::new();
            let mut reusable = HashMap::new();
            if needs_probe(alt) {
                let (root_probe_reg, root_inner_ty) =
                    self.emit_probe_root(scrutinee_local, scrutinee_type, &mut probe_temps, span);
                let (root_reg, root_ty) =
                    self.follow_probe_refs(root_probe_reg, root_inner_ty, &mut probe_temps, span);
                self.emit_probe(
                    root_reg,
                    root_ty,
                    alt,
                    probe_fail_block,
                    &mut probe_temps,
                    &mut reusable,
                    span,
                );
            }
            self.drop_registers(&probe_temps, span);
            if alt.has_binding() {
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
            self.terminate(MirTerminator::Goto(done_block), span);

            self.current = probe_fail_block;
            self.drop_registers(&probe_temps, span);
            self.terminate(MirTerminator::Goto(next_block), span);
            self.current = next_block;
        }
        self.pending_pattern_module_slots = saved_slots;

        self.current = else_block;
        self.emit(
            MirInstruction::DropLocal {
                local: scrutinee_local,
            },
            span,
        );
        if let Some(else_stmts) = else_branch {
            self.discard_result(span, |builder, output| {
                builder.statements(else_stmts, output, span)
            })?;
        }
        if self.is_open() {
            self.terminate(MirTerminator::MatchFail, span);
        }

        self.current = done_block;
        self.emit(
            MirInstruction::DropLocal {
                local: scrutinee_local,
            },
            span,
        );
        self.write_constant(target, &HirLiteral::Unit, span);
        Ok(())
    }

    fn emit_pattern_init_local(&mut self, local: LocalId, source: Register, span: Span) {
        let module_slot = self.pending_pattern_module_slots.get(&local).copied();
        self.emit(
            MirInstruction::InitLocal {
                module_slot,
                local,
                source,
            },
            span,
        );
    }

    pub(super) fn match_expression(
        &mut self,
        value: &HirExpression,
        scrutinee_type: &Type,
        arms: &[HirMatchArm],
        span: Span,
        target: ResultTarget,
    ) -> Result<(), CompileError> {
        let value_reg = self.expression(value)?;
        let scrutinee_local = self.alloc_local(
            matches!(scrutinee_type, Type::Reference { mutable: true, .. }),
            scrutinee_type.clone(),
        );
        self.emit(
            MirInstruction::InitLocal {
                module_slot: None,
                local: scrutinee_local,
                source: value_reg,
            },
            span,
        );
        self.scope_cleanups
            .push(vec![ScopeCleanup::Local(scrutinee_local)]);
        let join_block = self.block();

        let mut index = 0;
        while index < arms.len() {
            if !self.is_open() {
                break;
            }
            if let Some((owner, _)) = variant_head_arm(&arms[index]) {
                let mut run_end = index + 1;
                while run_end < arms.len()
                    && variant_head_arm(&arms[run_end]).is_some_and(|(next, _)| next == owner)
                {
                    run_end += 1;
                }
                if run_end - index >= 2 {
                    self.emit_variant_run(
                        scrutinee_local,
                        scrutinee_type,
                        owner,
                        &arms[index..run_end],
                        target,
                        join_block,
                        span,
                    )?;
                    index = run_end;
                    continue;
                }
            }

            let arm = &arms[index];
            if arm.guard.is_some() || contains_binding_or(&arm.pattern) {
                self.emit_general_arm(scrutinee_local, scrutinee_type, arm, target, join_block)?;
                index += 1;
                continue;
            }
            match &arm.pattern {
                HirPattern::Wildcard => {
                    if index + 1 == arms.len() {
                        self.emit(
                            MirInstruction::DropLocal {
                                local: scrutinee_local,
                            },
                            arm.span,
                        );
                    }
                    self.expression_into(&arm.expression, target)?;
                    self.terminate(MirTerminator::Goto(join_block), arm.span);
                }
                HirPattern::Binding(binding) => {
                    let moved = self.register_typed(scrutinee_type.clone());
                    self.emit(
                        MirInstruction::TakeLocal {
                            destination: moved,
                            local: scrutinee_local,
                        },
                        arm.span,
                    );
                    self.emit(
                        MirInstruction::InitLocal {
                            module_slot: None,
                            local: *binding,
                            source: moved,
                        },
                        arm.span,
                    );
                    self.expression_into(&arm.expression, target)?;
                    self.terminate(MirTerminator::Goto(join_block), arm.span);
                }
                pattern => {
                    let probe_fail_block = self.block();
                    let next_arm_block = self.block();
                    let mut probe_temps = Vec::new();
                    let mut reusable = HashMap::new();

                    let (root_probe_reg, root_inner_ty) = self.emit_probe_root(
                        scrutinee_local,
                        scrutinee_type,
                        &mut probe_temps,
                        arm.span,
                    );
                    let (root_reg, root_ty) = self.follow_probe_refs(
                        root_probe_reg,
                        root_inner_ty,
                        &mut probe_temps,
                        arm.span,
                    );

                    self.emit_probe(
                        root_reg,
                        root_ty,
                        pattern,
                        probe_fail_block,
                        &mut probe_temps,
                        &mut reusable,
                        arm.span,
                    );

                    self.emit_arm_finish(
                        scrutinee_local,
                        scrutinee_type,
                        arm,
                        &probe_temps,
                        Some((root_reg, root_ty)),
                        &reusable,
                        target,
                        join_block,
                    )?;

                    self.current = probe_fail_block;
                    self.drop_registers(&probe_temps, arm.span);
                    self.terminate(MirTerminator::Goto(next_arm_block), arm.span);
                    self.current = next_arm_block;
                }
            }
            index += 1;
        }

        if self.is_open() {
            self.terminate(MirTerminator::MatchFail, span);
        }
        self.current = join_block;
        self.scope_cleanups.pop();
        self.emit(
            MirInstruction::DropLocal {
                local: scrutinee_local,
            },
            span,
        );
        Ok(())
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "variant run dispatch coordinates scrutinee storage, grouped arms, target, and join block"
    )]
    fn emit_variant_run(
        &mut self,
        scrutinee_local: LocalId,
        scrutinee_type: &Type,
        owner: TypeId,
        run_arms: &[HirMatchArm],
        target: ResultTarget,
        join_block: BlockId,
        span: Span,
    ) -> Result<(), CompileError> {
        let mut root_temps = Vec::new();
        let (root_probe_reg, root_inner_ty) =
            self.emit_probe_root(scrutinee_local, scrutinee_type, &mut root_temps, span);
        let (root_reg, root_ty) =
            self.follow_probe_refs(root_probe_reg, root_inner_ty, &mut root_temps, span);

        let tag = self.register_typed(Type::Integer(IntegerType::U32));
        self.emit(
            MirInstruction::ReadTag {
                destination: tag,
                source: root_reg,
                type_id: owner,
            },
            span,
        );

        let mut buckets: BTreeMap<u32, Vec<&HirMatchArm>> = BTreeMap::new();
        for arm in run_arms {
            let (_, variant_index) =
                variant_head(&arm.pattern).expect("run arms share a variant head");
            buckets.entry(variant_index as u32).or_default().push(arm);
        }

        let run_miss_block = self.block();
        let after_run_block = self.block();
        let mut switch_targets = Vec::with_capacity(buckets.len());
        let mut bucket_blocks = Vec::with_capacity(buckets.len());
        for (variant_index, bucket) in buckets {
            let block = self.block();
            switch_targets.push((variant_index, block));
            bucket_blocks.push((variant_index as usize, block, bucket));
        }

        self.terminate(
            MirTerminator::SwitchTag {
                tag,
                targets: switch_targets,
                default: run_miss_block,
            },
            span,
        );

        for (variant_index, block, bucket) in bucket_blocks {
            self.current = block;
            if let Some(nested_owner) = Self::nested_single_variant_owner(&bucket) {
                self.emit_nested_variant_bucket(
                    scrutinee_local,
                    scrutinee_type,
                    owner,
                    variant_index,
                    nested_owner,
                    root_reg,
                    root_ty,
                    &root_temps,
                    &bucket,
                    run_miss_block,
                    target,
                    join_block,
                    span,
                )?;
                continue;
            }
            self.emit_variant_bucket(
                scrutinee_local,
                scrutinee_type,
                root_reg,
                root_ty,
                &root_temps,
                &bucket,
                run_miss_block,
                target,
                join_block,
            )?;
        }

        self.current = run_miss_block;
        self.drop_registers(&root_temps, span);
        self.terminate(MirTerminator::Goto(after_run_block), span);
        self.current = after_run_block;
        Ok(())
    }

    fn nested_single_variant_owner(bucket: &[&HirMatchArm]) -> Option<TypeId> {
        if bucket.len() < 2 {
            return None;
        }
        let (_, first_child) = single_variant_child(&bucket[0].pattern)?;
        let (owner, _) = variant_head(first_child)?;
        bucket[1..]
            .iter()
            .all(|arm| {
                single_variant_child(&arm.pattern)
                    .and_then(|(_, child)| variant_head(child))
                    .is_some_and(|(next_owner, _)| next_owner == owner)
            })
            .then_some(owner)
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "nested variant bucket shares outer projection across inner multi-way SwitchTag"
    )]
    fn emit_nested_variant_bucket(
        &mut self,
        scrutinee_local: LocalId,
        scrutinee_type: &Type,
        outer_owner: TypeId,
        outer_variant: usize,
        inner_owner: TypeId,
        root_reg: Register,
        root_ty: &Type,
        root_temps: &[Register],
        bucket: &[&HirMatchArm],
        outer_miss_block: BlockId,
        target: ResultTarget,
        join_block: BlockId,
        span: Span,
    ) -> Result<(), CompileError> {
        let (native, _) = single_variant_child(&bucket[0].pattern).expect("single variant child");
        let inner_field_ty = instantiate_nominal_field_type(
            self.types,
            outer_owner,
            Some(outer_variant),
            native,
            0,
            root_ty,
        );
        let inner_proj = self.register_typed(Type::Reference {
            mutable: false,
            inner: Box::new(inner_field_ty.clone()),
        });
        self.emit(
            MirInstruction::ProjectField {
                destination: inner_proj,
                source: root_reg,
                type_id: outer_owner,
                variant: Some(outer_variant),
                field: 0,
                access: FieldAccess::BorrowShared,
            },
            span,
        );

        let mut inner_probe_temps = vec![inner_proj];
        let (inner_reg, inner_ty) =
            self.follow_probe_refs(inner_proj, &inner_field_ty, &mut inner_probe_temps, span);

        let inner_tag = self.register_typed(Type::Integer(IntegerType::U32));
        self.emit(
            MirInstruction::ReadTag {
                destination: inner_tag,
                source: inner_reg,
                type_id: inner_owner,
            },
            span,
        );

        let mut inner_buckets: BTreeMap<u32, Vec<(&HirMatchArm, &HirPattern)>> = BTreeMap::new();
        for &arm in bucket {
            let (_, child) = single_variant_child(&arm.pattern).expect("single variant child");
            let (_, inner_variant) = variant_head(child).expect("inner variant head");
            inner_buckets
                .entry(inner_variant as u32)
                .or_default()
                .push((arm, child));
        }

        let inner_miss_block = self.block();
        let mut switch_targets = Vec::with_capacity(inner_buckets.len());
        let mut inner_blocks = Vec::with_capacity(inner_buckets.len());
        for (inner_variant, arms) in inner_buckets {
            let block = self.block();
            switch_targets.push((inner_variant, block));
            inner_blocks.push((block, arms));
        }

        self.terminate(
            MirTerminator::SwitchTag {
                tag: inner_tag,
                targets: switch_targets,
                default: inner_miss_block,
            },
            span,
        );

        let mut combined_outer_temps = root_temps.to_vec();
        combined_outer_temps.extend_from_slice(&inner_probe_temps);

        for (block, arms) in inner_blocks {
            self.current = block;
            for (pos, (arm, inner_pat)) in arms.iter().enumerate() {
                let mut arm_temps = Vec::new();
                let mut reusable = HashMap::new();
                reusable.insert((*inner_pat) as *const HirPattern, inner_proj);

                let has_probes = has_child_probes(inner_pat);
                let arm_fail_block = has_probes.then(|| self.block());
                if let Some(fail_block) = arm_fail_block {
                    self.emit_probe_children(
                        inner_reg,
                        inner_ty,
                        inner_pat,
                        fail_block,
                        &mut arm_temps,
                        &mut reusable,
                        arm.span,
                    );
                }

                let mut all_temps = combined_outer_temps.clone();
                all_temps.extend_from_slice(&arm_temps);
                self.emit_arm_finish(
                    scrutinee_local,
                    scrutinee_type,
                    arm,
                    &all_temps,
                    Some((root_reg, root_ty)),
                    &reusable,
                    target,
                    join_block,
                )?;

                if let Some(fail_block) = arm_fail_block {
                    self.current = fail_block;
                    self.drop_registers(&arm_temps, arm.span);
                    if pos + 1 < arms.len() {
                        let next_arm = self.block();
                        self.terminate(MirTerminator::Goto(next_arm), arm.span);
                        self.current = next_arm;
                    } else {
                        self.terminate(MirTerminator::Goto(inner_miss_block), arm.span);
                    }
                } else {
                    break;
                }
            }
        }

        self.current = inner_miss_block;
        self.drop_registers(&inner_probe_temps, span);
        self.terminate(MirTerminator::Goto(outer_miss_block), span);
        Ok(())
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "variant bucket lowers arms with a verified outer tag into a shared miss path"
    )]
    fn emit_variant_bucket(
        &mut self,
        scrutinee_local: LocalId,
        scrutinee_type: &Type,
        root_reg: Register,
        root_ty: &Type,
        root_temps: &[Register],
        bucket: &[&HirMatchArm],
        miss_block: BlockId,
        target: ResultTarget,
        join_block: BlockId,
    ) -> Result<(), CompileError> {
        for (pos, arm) in bucket.iter().enumerate() {
            let mut arm_temps = Vec::new();
            let mut reusable = HashMap::new();
            let has_probes = has_child_probes(&arm.pattern);
            let arm_fail_block = has_probes.then(|| self.block());
            if let Some(fail_block) = arm_fail_block {
                self.emit_probe_children(
                    root_reg,
                    root_ty,
                    &arm.pattern,
                    fail_block,
                    &mut arm_temps,
                    &mut reusable,
                    arm.span,
                );
            }

            let mut all_temps = root_temps.to_vec();
            all_temps.extend_from_slice(&arm_temps);
            self.emit_arm_finish(
                scrutinee_local,
                scrutinee_type,
                arm,
                &all_temps,
                Some((root_reg, root_ty)),
                &reusable,
                target,
                join_block,
            )?;

            if let Some(fail_block) = arm_fail_block {
                self.current = fail_block;
                self.drop_registers(&arm_temps, arm.span);
                if pos + 1 < bucket.len() {
                    let next_arm = self.block();
                    self.terminate(MirTerminator::Goto(next_arm), arm.span);
                    self.current = next_arm;
                } else {
                    self.terminate(MirTerminator::Goto(miss_block), arm.span);
                }
            } else {
                break;
            }
        }
        Ok(())
    }

    fn emit_probe_root<'t>(
        &mut self,
        scrutinee_local: LocalId,
        scrutinee_type: &'t Type,
        probe_temps: &mut Vec<Register>,
        span: Span,
    ) -> (Register, &'t Type) {
        match scrutinee_type {
            Type::Reference {
                mutable: false,
                inner,
            } => {
                let reg = self.register_typed(scrutinee_type.clone());
                self.emit(
                    MirInstruction::TakeLocal {
                        destination: reg,
                        local: scrutinee_local,
                    },
                    span,
                );
                probe_temps.push(reg);
                (reg, inner.as_ref())
            }
            other => {
                let ref_ty = Type::Reference {
                    mutable: false,
                    inner: Box::new(other.clone()),
                };
                let reg = self.register_typed(ref_ty);
                self.emit(
                    MirInstruction::BorrowLocal {
                        destination: reg,
                        local: scrutinee_local,
                        mutable: false,
                    },
                    span,
                );
                probe_temps.push(reg);
                (reg, other)
            }
        }
    }

    fn follow_probe_refs<'t>(
        &mut self,
        mut cur_reg: Register,
        mut cur_inner_ty: &'t Type,
        probe_temps: &mut Vec<Register>,
        span: Span,
    ) -> (Register, &'t Type) {
        while let Type::Reference { inner, .. } = cur_inner_ty {
            let next_reg = self.register_typed(Type::Reference {
                mutable: false,
                inner: inner.clone(),
            });
            self.emit(
                MirInstruction::FollowReference {
                    destination: next_reg,
                    source: cur_reg,
                },
                span,
            );
            probe_temps.push(next_reg);
            cur_reg = next_reg;
            cur_inner_ty = inner;
        }
        (cur_reg, cur_inner_ty)
    }

    fn drop_registers(&mut self, registers: &[Register], span: Span) {
        for &temp in registers.iter().rev() {
            self.emit(MirInstruction::DropRegister { register: temp }, span);
        }
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "arm finalization manages probe cleanup, shared projection reuse, binding, and arm body"
    )]
    fn emit_arm_finish(
        &mut self,
        scrutinee_local: LocalId,
        scrutinee_type: &Type,
        arm: &HirMatchArm,
        probe_temps: &[Register],
        shared_root: Option<(Register, &Type)>,
        reusable_shared: &HashMap<*const HirPattern, Register>,
        target: ResultTarget,
        join_block: BlockId,
    ) -> Result<(), CompileError> {
        let reuse_shared = matches!(scrutinee_type, Type::Reference { mutable: false, .. });
        let mut bind_temps = Vec::new();
        if arm.pattern.has_binding() {
            if reuse_shared && let Some((root_reg, root_ty)) = shared_root {
                bind_temps.extend_from_slice(probe_temps);
                self.emit_bind(
                    root_reg,
                    root_ty,
                    Some(false),
                    true,
                    &arm.pattern,
                    reusable_shared,
                    &mut bind_temps,
                    arm.span,
                );
            } else {
                // Release all read-only probe borrows before moving or mutably borrowing bindings.
                self.drop_registers(probe_temps, arm.span);
                let root_bind_reg = self.register_typed(scrutinee_type.clone());
                self.emit(
                    MirInstruction::TakeLocal {
                        destination: root_bind_reg,
                        local: scrutinee_local,
                    },
                    arm.span,
                );
                bind_temps.push(root_bind_reg);
                let empty = HashMap::new();
                self.emit_bind(
                    root_bind_reg,
                    scrutinee_type,
                    None,
                    false,
                    &arm.pattern,
                    &empty,
                    &mut bind_temps,
                    arm.span,
                );
            }
        } else {
            self.drop_registers(probe_temps, arm.span);
        }

        if !bind_temps.is_empty() {
            let cleanups = bind_temps
                .iter()
                .rev()
                .copied()
                .map(ScopeCleanup::Register)
                .collect();
            self.scope_cleanups.push(cleanups);
        }
        self.expression_into(&arm.expression, target)?;
        if !bind_temps.is_empty() {
            self.scope_cleanups.pop();
            self.drop_registers(&bind_temps, arm.span);
        }
        self.terminate(MirTerminator::Goto(join_block), arm.span);
        Ok(())
    }

    /// `cur_reg` always holds a reference (`&cur_inner_ty` or `&mut cur_inner_ty`).
    #[allow(
        clippy::too_many_arguments,
        reason = "recursive probe tracks current ref, inner type, fail target, temps, and reusable projections"
    )]
    fn emit_probe(
        &mut self,
        cur_reg: Register,
        cur_inner_ty: &Type,
        pattern: &HirPattern,
        fail_block: BlockId,
        probe_temps: &mut Vec<Register>,
        reusable: &mut HashMap<*const HirPattern, Register>,
        span: Span,
    ) {
        if !needs_probe(pattern) {
            return;
        }
        let (cur_reg, cur_inner_ty) =
            self.follow_probe_refs(cur_reg, cur_inner_ty, probe_temps, span);

        match pattern {
            HirPattern::Wildcard | HirPattern::Binding(_) => {}
            HirPattern::At { pattern, .. } => {
                self.emit_probe(
                    cur_reg,
                    cur_inner_ty,
                    pattern,
                    fail_block,
                    probe_temps,
                    reusable,
                    span,
                );
            }
            HirPattern::Or(alternatives) => {
                let or_ok_block = self.block();
                for (alt_idx, alt) in alternatives.iter().enumerate() {
                    let alt_fail = self.block();
                    let mut alt_temps = Vec::new();
                    let mut alt_reusable = HashMap::new();
                    self.emit_probe(
                        cur_reg,
                        cur_inner_ty,
                        alt,
                        alt_fail,
                        &mut alt_temps,
                        &mut alt_reusable,
                        span,
                    );
                    self.drop_registers(&alt_temps, span);
                    self.terminate(MirTerminator::Goto(or_ok_block), span);
                    self.current = alt_fail;
                    self.drop_registers(&alt_temps, span);
                    if alt_idx + 1 == alternatives.len() {
                        self.terminate(MirTerminator::Goto(fail_block), span);
                    }
                }
                self.current = or_ok_block;
            }
            HirPattern::Literal(literal) => {
                let const_ty = literal.ty();
                let const_reg = self.register_typed(const_ty.clone());
                self.write_constant(ResultTarget::Register(const_reg), literal, span);
                let cond = self.register_typed(Type::Bool);
                match cur_inner_ty {
                    Type::Integer(integer) => {
                        let value_reg = self.register_typed(Type::Integer(*integer));
                        self.emit(
                            MirInstruction::Dereference {
                                destination: value_reg,
                                source: cur_reg,
                            },
                            span,
                        );
                        self.emit(
                            MirInstruction::IntegerBinary {
                                destination: cond,
                                left: value_reg,
                                operator: BinaryOp::Equal,
                                right: const_reg,
                                integer: *integer,
                            },
                            span,
                        );
                    }
                    Type::Float(float) => {
                        let value_reg = self.register_typed(Type::Float(*float));
                        self.emit(
                            MirInstruction::Dereference {
                                destination: value_reg,
                                source: cur_reg,
                            },
                            span,
                        );
                        self.emit(
                            MirInstruction::FloatBinary {
                                destination: cond,
                                left: value_reg,
                                operator: BinaryOp::Equal,
                                right: const_reg,
                                float: *float,
                            },
                            span,
                        );
                    }
                    Type::Str => {
                        self.emit(
                            MirInstruction::Binary {
                                destination: cond,
                                left: cur_reg,
                                operator: BinaryOp::Equal,
                                right: const_reg,
                            },
                            span,
                        );
                    }
                    Type::String => {
                        let const_ref = self.register_typed(Type::Reference {
                            mutable: false,
                            inner: Box::new(Type::String),
                        });
                        self.emit(
                            MirInstruction::BorrowTemporary {
                                destination: const_ref,
                                source: const_reg,
                                mutable: false,
                            },
                            span,
                        );
                        self.emit(
                            MirInstruction::Binary {
                                destination: cond,
                                left: cur_reg,
                                operator: BinaryOp::Equal,
                                right: const_ref,
                            },
                            span,
                        );
                    }
                    other => {
                        let value_reg = self.register_typed(other.clone());
                        self.emit(
                            MirInstruction::Dereference {
                                destination: value_reg,
                                source: cur_reg,
                            },
                            span,
                        );
                        self.emit(
                            MirInstruction::Binary {
                                destination: cond,
                                left: value_reg,
                                operator: BinaryOp::Equal,
                                right: const_reg,
                            },
                            span,
                        );
                    }
                }
                let ok_block = self.block();
                self.terminate(
                    MirTerminator::Branch {
                        condition: cond,
                        then_block: ok_block,
                        else_block: fail_block,
                    },
                    span,
                );
                self.current = ok_block;
            }
            HirPattern::Tuple { .. } | HirPattern::Array { .. } => {
                self.emit_probe_children(
                    cur_reg,
                    cur_inner_ty,
                    pattern,
                    fail_block,
                    probe_temps,
                    reusable,
                    span,
                );
            }
            HirPattern::Record { owner, variant, .. } => {
                if let Some(variant_index) = *variant {
                    let tag = self.register_typed(Type::Integer(IntegerType::U32));
                    self.emit(
                        MirInstruction::ReadTag {
                            destination: tag,
                            source: cur_reg,
                            type_id: *owner,
                        },
                        span,
                    );
                    let ok_block = self.block();
                    self.terminate(
                        MirTerminator::SwitchTag {
                            tag,
                            targets: vec![(variant_index as u32, ok_block)],
                            default: fail_block,
                        },
                        span,
                    );
                    self.current = ok_block;
                }
                self.emit_probe_children(
                    cur_reg,
                    cur_inner_ty,
                    pattern,
                    fail_block,
                    probe_temps,
                    reusable,
                    span,
                );
            }
            HirPattern::Variant { id, .. } => {
                let tag = self.register_typed(Type::Integer(IntegerType::U32));
                self.emit(
                    MirInstruction::ReadTag {
                        destination: tag,
                        source: cur_reg,
                        type_id: id.owner,
                    },
                    span,
                );
                let ok_block = self.block();
                self.terminate(
                    MirTerminator::SwitchTag {
                        tag,
                        targets: vec![(id.index as u32, ok_block)],
                        default: fail_block,
                    },
                    span,
                );
                self.current = ok_block;
                self.emit_probe_children(
                    cur_reg,
                    cur_inner_ty,
                    pattern,
                    fail_block,
                    probe_temps,
                    reusable,
                    span,
                );
            }
        }
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "child probe projects record/variant fields after the outer tag is already verified"
    )]
    fn emit_probe_children(
        &mut self,
        cur_reg: Register,
        cur_inner_ty: &Type,
        pattern: &HirPattern,
        fail_block: BlockId,
        probe_temps: &mut Vec<Register>,
        reusable: &mut HashMap<*const HirPattern, Register>,
        span: Span,
    ) {
        match pattern {
            HirPattern::Tuple {
                prefix,
                suffix,
                has_rest,
            } => {
                let Type::Tuple(types) = cur_inner_ty else {
                    return;
                };
                for (index, (child, elem_ty)) in prefix.iter().zip(types).enumerate() {
                    if !needs_probe(child) {
                        continue;
                    }
                    let child_ref = self.register_typed(Type::Reference {
                        mutable: false,
                        inner: Box::new(elem_ty.clone()),
                    });
                    self.emit(
                        MirInstruction::ProjectElement {
                            destination: child_ref,
                            source: cur_reg,
                            index,
                            access: FieldAccess::BorrowShared,
                        },
                        span,
                    );
                    probe_temps.push(child_ref);
                    reusable.insert(child as *const HirPattern, child_ref);
                    self.emit_probe(
                        child_ref,
                        elem_ty,
                        child,
                        fail_block,
                        probe_temps,
                        reusable,
                        span,
                    );
                }
                if *has_rest {
                    let suffix_start = types.len().saturating_sub(suffix.len());
                    for (offset, (child, elem_ty)) in
                        suffix.iter().zip(&types[suffix_start..]).enumerate()
                    {
                        if !needs_probe(child) {
                            continue;
                        }
                        let child_ref = self.register_typed(Type::Reference {
                            mutable: false,
                            inner: Box::new(elem_ty.clone()),
                        });
                        self.emit(
                            MirInstruction::ProjectElement {
                                destination: child_ref,
                                source: cur_reg,
                                index: suffix_start + offset,
                                access: FieldAccess::BorrowShared,
                            },
                            span,
                        );
                        probe_temps.push(child_ref);
                        reusable.insert(child as *const HirPattern, child_ref);
                        self.emit_probe(
                            child_ref,
                            elem_ty,
                            child,
                            fail_block,
                            probe_temps,
                            reusable,
                            span,
                        );
                    }
                }
            }
            HirPattern::Array {
                prefix,
                suffix,
                has_rest,
            } => {
                let Type::Array { element, length } = cur_inner_ty else {
                    return;
                };
                for (index, child) in prefix.iter().enumerate() {
                    if !needs_probe(child) {
                        continue;
                    }
                    let child_ref = self.register_typed(Type::Reference {
                        mutable: false,
                        inner: Box::new((**element).clone()),
                    });
                    self.emit(
                        MirInstruction::ProjectElement {
                            destination: child_ref,
                            source: cur_reg,
                            index,
                            access: FieldAccess::BorrowShared,
                        },
                        span,
                    );
                    probe_temps.push(child_ref);
                    reusable.insert(child as *const HirPattern, child_ref);
                    self.emit_probe(
                        child_ref,
                        element,
                        child,
                        fail_block,
                        probe_temps,
                        reusable,
                        span,
                    );
                }
                if *has_rest {
                    let suffix_start = length.saturating_sub(suffix.len());
                    for (offset, child) in suffix.iter().enumerate() {
                        if !needs_probe(child) {
                            continue;
                        }
                        let child_ref = self.register_typed(Type::Reference {
                            mutable: false,
                            inner: Box::new((**element).clone()),
                        });
                        self.emit(
                            MirInstruction::ProjectElement {
                                destination: child_ref,
                                source: cur_reg,
                                index: suffix_start + offset,
                                access: FieldAccess::BorrowShared,
                            },
                            span,
                        );
                        probe_temps.push(child_ref);
                        reusable.insert(child as *const HirPattern, child_ref);
                        self.emit_probe(
                            child_ref,
                            element,
                            child,
                            fail_block,
                            probe_temps,
                            reusable,
                            span,
                        );
                    }
                }
            }
            HirPattern::Record {
                owner,
                variant,
                fields,
            } => {
                for (field_index, child) in fields {
                    if !needs_probe(child) {
                        continue;
                    }
                    let field_ty = instantiate_nominal_field_type(
                        self.types,
                        *owner,
                        *variant,
                        None,
                        *field_index,
                        cur_inner_ty,
                    );
                    let child_ref = self.register_typed(Type::Reference {
                        mutable: false,
                        inner: Box::new(field_ty.clone()),
                    });
                    self.emit(
                        MirInstruction::ProjectField {
                            destination: child_ref,
                            source: cur_reg,
                            type_id: *owner,
                            variant: *variant,
                            field: *field_index,
                            access: FieldAccess::BorrowShared,
                        },
                        span,
                    );
                    probe_temps.push(child_ref);
                    reusable.insert(child as *const HirPattern, child_ref);
                    self.emit_probe(
                        child_ref,
                        &field_ty,
                        child,
                        fail_block,
                        probe_temps,
                        reusable,
                        span,
                    );
                }
            }
            HirPattern::Variant {
                id,
                fields: Some(children),
            } => {
                for (field_index, child) in children.iter().enumerate() {
                    if !needs_probe(child) {
                        continue;
                    }
                    let field_ty = instantiate_nominal_field_type(
                        self.types,
                        id.owner,
                        Some(id.index),
                        id.native,
                        field_index,
                        cur_inner_ty,
                    );
                    let child_ref = self.register_typed(Type::Reference {
                        mutable: false,
                        inner: Box::new(field_ty.clone()),
                    });
                    self.emit(
                        MirInstruction::ProjectField {
                            destination: child_ref,
                            source: cur_reg,
                            type_id: id.owner,
                            variant: Some(id.index),
                            field: field_index,
                            access: FieldAccess::BorrowShared,
                        },
                        span,
                    );
                    probe_temps.push(child_ref);
                    reusable.insert(child as *const HirPattern, child_ref);
                    self.emit_probe(
                        child_ref,
                        &field_ty,
                        child,
                        fail_block,
                        probe_temps,
                        reusable,
                        span,
                    );
                }
            }
            _ => {}
        }
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "recursive pattern binding tracks current register, inner type, borrow mode, reusable refs, and temp stack"
    )]
    fn emit_bind(
        &mut self,
        mut cur_reg: Register,
        mut cur_ty: &Type,
        mut borrowed: Option<bool>,
        mut reg_has_outer_ref: bool,
        pattern: &HirPattern,
        reusable_shared: &HashMap<*const HirPattern, Register>,
        bind_temps: &mut Vec<Register>,
        span: Span,
    ) {
        if !pattern.has_binding() {
            return;
        }
        while let Type::Reference { mutable, inner } = cur_ty
            && matches!(
                pattern,
                HirPattern::Tuple { .. }
                    | HirPattern::Array { .. }
                    | HirPattern::Record { .. }
                    | HirPattern::Variant { .. }
            )
        {
            let next_mut = *mutable && borrowed.unwrap_or(true);
            if reg_has_outer_ref {
                let next_reg = self.register_typed(cur_ty.clone());
                self.emit(
                    MirInstruction::FollowReference {
                        destination: next_reg,
                        source: cur_reg,
                    },
                    span,
                );
                bind_temps.push(next_reg);
                cur_reg = next_reg;
            }
            if !next_mut && *mutable {
                let downgraded = self.register_typed(Type::Reference {
                    mutable: false,
                    inner: inner.clone(),
                });
                self.emit(
                    MirInstruction::Reborrow {
                        destination: downgraded,
                        source: cur_reg,
                        mutable: false,
                    },
                    span,
                );
                bind_temps.push(downgraded);
                cur_reg = downgraded;
            }
            borrowed = Some(next_mut);
            reg_has_outer_ref = true;
            cur_ty = inner;
        }

        let access = match borrowed {
            Some(true) => FieldAccess::BorrowMut,
            Some(false) => FieldAccess::BorrowShared,
            None => FieldAccess::Move,
        };

        match pattern {
            HirPattern::Binding(local) => {
                let source = if let Some(mutable) = borrowed {
                    let reborrowed = self.register_typed(Type::Reference {
                        mutable,
                        inner: Box::new(cur_ty.clone()),
                    });
                    self.emit(
                        MirInstruction::Reborrow {
                            destination: reborrowed,
                            source: cur_reg,
                            mutable,
                        },
                        span,
                    );
                    reborrowed
                } else if let Type::Reference { mutable, .. } = cur_ty {
                    let reborrowed = self.register_typed(cur_ty.clone());
                    self.emit(
                        MirInstruction::Reborrow {
                            destination: reborrowed,
                            source: cur_reg,
                            mutable: *mutable,
                        },
                        span,
                    );
                    reborrowed
                } else {
                    cur_reg
                };
                self.emit_pattern_init_local(*local, source, span);
            }
            HirPattern::At { binding, pattern } => {
                if pattern.has_binding() {
                    self.emit_bind(
                        cur_reg,
                        cur_ty,
                        borrowed,
                        reg_has_outer_ref,
                        pattern,
                        reusable_shared,
                        bind_temps,
                        span,
                    );
                }
                let source = if let Some(mutable) = borrowed {
                    let reborrowed = self.register_typed(Type::Reference {
                        mutable,
                        inner: Box::new(cur_ty.clone()),
                    });
                    self.emit(
                        MirInstruction::Reborrow {
                            destination: reborrowed,
                            source: cur_reg,
                            mutable,
                        },
                        span,
                    );
                    reborrowed
                } else if let Type::Reference { mutable, .. } = cur_ty {
                    let reborrowed = self.register_typed(cur_ty.clone());
                    self.emit(
                        MirInstruction::Reborrow {
                            destination: reborrowed,
                            source: cur_reg,
                            mutable: *mutable,
                        },
                        span,
                    );
                    reborrowed
                } else {
                    cur_reg
                };
                self.emit_pattern_init_local(*binding, source, span);
            }
            HirPattern::Tuple {
                prefix,
                suffix,
                has_rest,
            } => {
                let Type::Tuple(types) = cur_ty else {
                    return;
                };
                let suffix_start = types.len().saturating_sub(suffix.len());
                let indexed = prefix
                    .iter()
                    .enumerate()
                    .map(|(i, c)| (i, c, &types[i]))
                    .chain(
                        (*has_rest)
                            .then(|| {
                                suffix
                                    .iter()
                                    .enumerate()
                                    .map(|(o, c)| (suffix_start + o, c, &types[suffix_start + o]))
                            })
                            .into_iter()
                            .flatten(),
                    );
                for (index, child, elem_ty) in indexed {
                    if !child.has_binding() {
                        continue;
                    }
                    let child_reg = if borrowed == Some(false)
                        && let Some(&reused) = reusable_shared.get(&(child as *const HirPattern))
                    {
                        reused
                    } else {
                        let child_reg_ty = match borrowed {
                            Some(mutable) => Type::Reference {
                                mutable,
                                inner: Box::new(elem_ty.clone()),
                            },
                            None => elem_ty.clone(),
                        };
                        let child_reg = self.register_typed(child_reg_ty);
                        self.emit(
                            MirInstruction::ProjectElement {
                                destination: child_reg,
                                source: cur_reg,
                                index,
                                access,
                            },
                            span,
                        );
                        if !matches!(child, HirPattern::Binding(_)) {
                            bind_temps.push(child_reg);
                        }
                        child_reg
                    };
                    if let HirPattern::Binding(local) = child {
                        self.emit_pattern_init_local(*local, child_reg, span);
                    } else {
                        self.emit_bind(
                            child_reg,
                            elem_ty,
                            borrowed,
                            borrowed.is_some(),
                            child,
                            reusable_shared,
                            bind_temps,
                            span,
                        );
                    }
                }
            }
            HirPattern::Array {
                prefix,
                suffix,
                has_rest,
            } => {
                let Type::Array { element, length } = cur_ty else {
                    return;
                };
                let suffix_start = length.saturating_sub(suffix.len());
                // Owned arrays with > 64 elements track a single whole-array drop bit in the VM,
                // so move every element into temps/locals before the parent drop bit is cleared.
                let drain_unmoved = borrowed.is_none() && *length > 64;
                let mut bound_indices = std::collections::HashSet::new();
                let indexed = prefix.iter().enumerate().chain(
                    (*has_rest)
                        .then(|| {
                            suffix
                                .iter()
                                .enumerate()
                                .map(|(o, c)| (suffix_start + o, c))
                        })
                        .into_iter()
                        .flatten(),
                );
                for (index, child) in indexed {
                    if !child.has_binding() {
                        continue;
                    }
                    bound_indices.insert(index);
                    let child_reg = if borrowed == Some(false)
                        && let Some(&reused) = reusable_shared.get(&(child as *const HirPattern))
                    {
                        reused
                    } else {
                        let child_reg_ty = match borrowed {
                            Some(mutable) => Type::Reference {
                                mutable,
                                inner: Box::new((**element).clone()),
                            },
                            None => (**element).clone(),
                        };
                        let child_reg = self.register_typed(child_reg_ty);
                        self.emit(
                            MirInstruction::ProjectElement {
                                destination: child_reg,
                                source: cur_reg,
                                index,
                                access,
                            },
                            span,
                        );
                        if !matches!(child, HirPattern::Binding(_)) {
                            bind_temps.push(child_reg);
                        }
                        child_reg
                    };
                    if let HirPattern::Binding(local) = child {
                        self.emit_pattern_init_local(*local, child_reg, span);
                    } else {
                        self.emit_bind(
                            child_reg,
                            element,
                            borrowed,
                            borrowed.is_some(),
                            child,
                            reusable_shared,
                            bind_temps,
                            span,
                        );
                    }
                }
                if drain_unmoved {
                    for index in 0..*length {
                        if bound_indices.contains(&index) {
                            continue;
                        }
                        let temp = self.register_typed((**element).clone());
                        self.emit(
                            MirInstruction::ProjectElement {
                                destination: temp,
                                source: cur_reg,
                                index,
                                access,
                            },
                            span,
                        );
                        bind_temps.push(temp);
                    }
                }
            }
            HirPattern::Record {
                owner,
                variant,
                fields,
            } => {
                for (field_index, child) in fields {
                    if !child.has_binding() {
                        continue;
                    }
                    let field_ty = instantiate_nominal_field_type(
                        self.types,
                        *owner,
                        *variant,
                        None,
                        *field_index,
                        cur_ty,
                    );
                    let child_reg = if borrowed == Some(false)
                        && let Some(&reused) = reusable_shared.get(&(child as *const HirPattern))
                    {
                        reused
                    } else {
                        let child_reg_ty = match borrowed {
                            Some(mutable) => Type::Reference {
                                mutable,
                                inner: Box::new(field_ty.clone()),
                            },
                            None => field_ty.clone(),
                        };
                        let child_reg = self.register_typed(child_reg_ty);
                        self.emit(
                            MirInstruction::ProjectField {
                                destination: child_reg,
                                source: cur_reg,
                                type_id: *owner,
                                variant: *variant,
                                field: *field_index,
                                access,
                            },
                            span,
                        );
                        if !matches!(child, HirPattern::Binding(_)) {
                            bind_temps.push(child_reg);
                        }
                        child_reg
                    };
                    if let HirPattern::Binding(local) = child {
                        self.emit_pattern_init_local(*local, child_reg, span);
                    } else {
                        self.emit_bind(
                            child_reg,
                            &field_ty,
                            borrowed,
                            borrowed.is_some(),
                            child,
                            reusable_shared,
                            bind_temps,
                            span,
                        );
                    }
                }
            }
            HirPattern::Variant {
                id,
                fields: Some(children),
            } => {
                for (field_index, child) in children.iter().enumerate() {
                    if !child.has_binding() {
                        continue;
                    }
                    let field_ty = instantiate_nominal_field_type(
                        self.types,
                        id.owner,
                        Some(id.index),
                        id.native,
                        field_index,
                        cur_ty,
                    );
                    let child_reg = if borrowed == Some(false)
                        && let Some(&reused) = reusable_shared.get(&(child as *const HirPattern))
                    {
                        reused
                    } else {
                        let child_reg_ty = match borrowed {
                            Some(mutable) => Type::Reference {
                                mutable,
                                inner: Box::new(field_ty.clone()),
                            },
                            None => field_ty.clone(),
                        };
                        let child_reg = self.register_typed(child_reg_ty);
                        self.emit(
                            MirInstruction::ProjectField {
                                destination: child_reg,
                                source: cur_reg,
                                type_id: id.owner,
                                variant: Some(id.index),
                                field: field_index,
                                access,
                            },
                            span,
                        );
                        if !matches!(child, HirPattern::Binding(_)) {
                            bind_temps.push(child_reg);
                        }
                        child_reg
                    };
                    if let HirPattern::Binding(local) = child {
                        self.emit_pattern_init_local(*local, child_reg, span);
                    } else {
                        self.emit_bind(
                            child_reg,
                            &field_ty,
                            borrowed,
                            borrowed.is_some(),
                            child,
                            reusable_shared,
                            bind_temps,
                            span,
                        );
                    }
                }
            }
            _ => {}
        }
    }
}
