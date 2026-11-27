use crate::{
    ast::{LogicalOp, UnaryOp},
    bytecode::CompileError,
    hir::{
        HirExpression, HirFunction, HirLiteral, HirMatchArm, HirProgram, HirProjection,
        HirStatement, LocalId,
    },
    source::Span,
};

mod cleanup;
mod control_flow;
mod ir;
mod places;
mod results;
mod statements;

use cleanup::ScopeCleanup;
use results::ResultTarget;

pub use ir::*;

pub(crate) fn lower(program: HirProgram) -> Result<MirProgram, CompileError> {
    let functions = program
        .functions
        .into_iter()
        .map(|function| {
            Builder::new(&program.module_slots, function.local_count).function(function)
        })
        .collect::<Result<_, _>>()?;
    Ok(MirProgram {
        data: program.data,
        sources: program.sources,
        functions,
        types: program.types,
        iterators: program.iterators,
        trait_implementations: program.trait_implementations,
        entry: program.entry,
    })
}

struct LoopContext {
    continue_block: BlockId,
    break_block: BlockId,
    result: ResultTarget,
    cleanup_depth: usize,
}

struct Builder<'a> {
    module_slots: &'a std::collections::HashMap<rils_frontend::DefId, usize>,
    module_aliases: std::collections::HashMap<LocalId, usize>,
    blocks: Vec<BasicBlock>,
    current: BlockId,
    constants: Vec<HirLiteral>,
    register_count: usize,
    unused_results: Vec<Option<Register>>,
    local_count: usize,
    loops: Vec<LoopContext>,
    scope_cleanups: Vec<Vec<ScopeCleanup>>,
}

impl<'a> Builder<'a> {
    fn new(
        module_slots: &'a std::collections::HashMap<rils_frontend::DefId, usize>,
        local_count: usize,
    ) -> Self {
        Self {
            module_slots,
            module_aliases: Default::default(),
            blocks: vec![BasicBlock {
                instructions: Vec::new(),
                terminator: None,
            }],
            current: 0,
            constants: Vec::new(),
            register_count: 0,
            unused_results: Vec::new(),
            local_count,
            loops: Vec::new(),
            scope_cleanups: Vec::new(),
        }
    }

    fn function(mut self, mut function: HirFunction) -> Result<MirFunction, CompileError> {
        self.module_aliases = function
            .module_locals
            .into_iter()
            .map(|(slot, local)| (local, slot))
            .collect();
        for (parameter, annotation) in function.parameter_types.iter().enumerate() {
            let Some(annotation) = annotation else {
                continue;
            };
            if !matches!(
                annotation,
                crate::types::Type::Option(_)
                    | crate::types::Type::Result(_, _)
                    | crate::types::Type::Named { .. }
            ) {
                continue;
            }
            let local = function.capture_count + parameter;
            let source = self.register();
            self.emit(
                MirInstruction::TakeLocal {
                    destination: source,
                    local,
                },
                function.span,
            );
            self.emit(
                MirInstruction::InitLocal {
                    module_slot: None,
                    local,
                    source,
                    type_annotation: Some(annotation.clone()),
                },
                function.span,
            );
        }
        let result = self.register();
        self.statements(
            &function.statements,
            ResultTarget::Register(result),
            function.span,
        )?;
        if self.is_open() {
            self.terminate(MirTerminator::Return(result), function.span);
        }
        function.local_mutability.resize(self.local_count, false);
        Ok(MirFunction {
            capability: function.capability,
            parameter_capabilities: function.parameter_capabilities,
            name: function.name,
            exported: function.exported,
            blocks: self.blocks,
            constants: self.constants,
            register_count: self.register_count,
            local_count: self.local_count,
            local_mutability: function.local_mutability,
            parameter_count: function.parameter_count,
            parameter_types: function.parameter_types,
            return_type: function.return_type,
            capture_count: function.capture_count,
            span: function.span,
        })
    }

    fn dereference_operand(
        &mut self,
        expression: &HirExpression,
    ) -> Result<Register, CompileError> {
        if let HirExpression::Unary {
            operator: UnaryOp::Dereference,
            operand,
            span,
        } = expression
        {
            let source = self.dereference_operand(operand)?;
            let destination = self.register();
            self.emit(
                MirInstruction::FollowReference {
                    destination,
                    source,
                },
                *span,
            );
            Ok(destination)
        } else {
            self.expression(expression)
        }
    }

    fn expression(&mut self, expression: &HirExpression) -> Result<Register, CompileError> {
        let result = self.register();
        self.expression_into(expression, ResultTarget::Register(result))?;
        Ok(result)
    }

    fn expression_into(
        &mut self,
        expression: &HirExpression,
        target: ResultTarget,
    ) -> Result<(), CompileError> {
        match expression {
            HirExpression::ApplyStorage {
                value,
                expected,
                span,
            } => {
                let source = self.expression(value)?;
                let destination = self.result_register(target);
                self.emit(
                    MirInstruction::ApplyStorage {
                        destination,
                        source,
                        expected: expected.clone(),
                    },
                    *span,
                );
            }
            HirExpression::Literal { value, span } => {
                self.write_constant(target, value, *span);
            }
            HirExpression::Local { local, span } => {
                let destination = self.result_register(target);
                self.emit(
                    MirInstruction::TakeLocal {
                        destination,
                        local: *local,
                    },
                    *span,
                );
            }
            HirExpression::Function { function, span } => {
                let destination = self.result_register(target);
                self.emit(
                    MirInstruction::LoadFunction {
                        destination,
                        function: *function,
                    },
                    *span,
                );
            }
            HirExpression::BindMethod {
                function,
                receiver,
                span,
            } => {
                let receiver = self.expression(receiver)?;
                let destination = self.result_register(target);
                self.emit(
                    MirInstruction::BindMethod {
                        destination,
                        function: *function,
                        receiver,
                    },
                    *span,
                );
            }
            HirExpression::BorrowTemporary {
                value,
                mutable,
                span,
            } => {
                let source = self.expression(value)?;
                let destination = self.result_register(target);
                self.emit(
                    MirInstruction::BorrowTemporary {
                        destination,
                        source,
                        mutable: *mutable,
                    },
                    *span,
                );
            }
            HirExpression::Reborrow {
                reference,
                mutable,
                span,
            } => {
                let source = self.expression(reference)?;
                let destination = self.result_register(target);
                self.emit(
                    MirInstruction::Reborrow {
                        destination,
                        source,
                        mutable: *mutable,
                    },
                    *span,
                );
            }
            HirExpression::Place { place, span } => {
                let place = self.place(place.local, &place.projections)?;
                let destination = self.result_register(target);
                self.emit(MirInstruction::TakePlace { destination, place }, *span);
            }
            HirExpression::ProjectTemporary {
                owner,
                projections,
                borrow,
                span,
            } => self.project_temporary(owner, projections, *borrow, *span, target)?,
            HirExpression::Assign { local, value, span } => {
                let value = self.expression(value)?;
                self.emit(
                    MirInstruction::StoreLocal {
                        local: *local,
                        source: value,
                    },
                    *span,
                );
                self.write_constant(target, &HirLiteral::Unit, *span);
            }
            HirExpression::AssignPlace { place, value, span } => {
                let place = self.place(place.local, &place.projections)?;
                let source = self.expression(value)?;
                self.emit(MirInstruction::StorePlace { place, source }, *span);
                self.write_constant(target, &HirLiteral::Unit, *span);
            }
            HirExpression::AssignDereference {
                reference,
                value,
                span,
            } => {
                let reference = self.expression(reference)?;
                let value = self.expression(value)?;
                self.emit(
                    MirInstruction::StoreDereference {
                        reference,
                        source: value,
                    },
                    *span,
                );
                self.write_constant(target, &HirLiteral::Unit, *span);
            }
            HirExpression::BorrowLocal {
                local,
                mutable,
                span,
            } => {
                let destination = self.result_register(target);
                self.emit(
                    MirInstruction::BorrowLocal {
                        destination,
                        local: *local,
                        mutable: *mutable,
                    },
                    *span,
                );
            }
            HirExpression::BorrowPlace {
                place,
                mutable,
                span,
            } => {
                let place = self.place(place.local, &place.projections)?;
                let destination = self.result_register(target);
                self.emit(
                    MirInstruction::BorrowPlace {
                        destination,
                        place,
                        mutable: *mutable,
                    },
                    *span,
                );
            }
            HirExpression::Unary {
                operator,
                operand,
                span,
            } => {
                let operand = if *operator == UnaryOp::Dereference {
                    self.dereference_operand(operand)?
                } else {
                    self.expression(operand)?
                };
                let destination = self.result_register(target);
                if *operator == UnaryOp::Dereference {
                    self.emit(
                        MirInstruction::Dereference {
                            destination,
                            source: operand,
                        },
                        *span,
                    );
                } else {
                    self.emit(
                        MirInstruction::Unary {
                            destination,
                            operator: *operator,
                            operand,
                        },
                        *span,
                    );
                }
            }
            HirExpression::Cast {
                operand,
                target: integer,
                span,
            } => {
                let source = self.expression(operand)?;
                let destination = self.result_register(target);
                self.emit(
                    MirInstruction::Cast {
                        destination,
                        source,
                        target: *integer,
                    },
                    *span,
                );
            }
            HirExpression::Binary {
                left,
                operator,
                right,
                integer,
                span,
            } => {
                let left = self.expression(left)?;
                let right = self.expression(right)?;
                let destination = self.result_register(target);
                self.emit(
                    MirInstruction::Binary {
                        destination,
                        left,
                        operator: *operator,
                        right,
                        integer: *integer,
                    },
                    *span,
                );
            }
            HirExpression::Logical {
                left,
                operator,
                right,
                span,
            } => self.logical_expression(left, *operator, right, *span, target)?,
            HirExpression::Call {
                function,
                arguments,
                span,
            } => {
                let arguments = arguments
                    .iter()
                    .map(|argument| self.expression(argument))
                    .collect::<Result<Vec<_>, _>>()?;
                let destination = self.result_register(target);
                self.emit(
                    MirInstruction::Call {
                        destination,
                        function: *function,
                        arguments,
                    },
                    *span,
                );
            }
            HirExpression::CallValue {
                callee,
                arguments,
                span,
            } => {
                let callee = self.expression(callee)?;
                let arguments = arguments
                    .iter()
                    .map(|argument| self.expression(argument))
                    .collect::<Result<Vec<_>, _>>()?;
                let destination = self.result_register(target);
                self.emit(
                    MirInstruction::CallValue {
                        destination,
                        callee,
                        arguments,
                    },
                    *span,
                );
            }
            HirExpression::CallImport {
                name,
                signature,
                capability,
                arguments,
                span,
            } => {
                let arguments = arguments
                    .iter()
                    .map(|argument| self.expression(argument))
                    .collect::<Result<Vec<_>, _>>()?;
                let destination = self.result_register(target);
                self.emit(
                    MirInstruction::CallImport {
                        destination,
                        name: name.clone(),
                        signature: signature.clone(),
                        capability: capability.clone(),
                        arguments,
                    },
                    *span,
                );
            }
            HirExpression::CallNative {
                symbol,
                return_type,
                arguments,
                span,
            } => {
                let arguments = arguments
                    .iter()
                    .map(|argument| self.expression(argument))
                    .collect::<Result<Vec<_>, _>>()?;
                let destination = self.result_register(target);
                self.emit(
                    MirInstruction::CallNative {
                        destination,
                        symbol: symbol.clone(),
                        return_type: return_type.clone(),
                        arguments,
                    },
                    *span,
                );
            }
            HirExpression::IntoIterator { value, span } => {
                let source = self.expression(value)?;
                let destination = self.result_register(target);
                self.emit(
                    MirInstruction::IntoIterator {
                        destination,
                        source,
                    },
                    *span,
                );
            }
            HirExpression::ConstructRecord {
                type_id,
                expected,
                variant,
                fields,
                span,
            } => {
                let fields = fields
                    .iter()
                    .map(|(name, value)| Ok((name.clone(), self.expression(value)?)))
                    .collect::<Result<_, CompileError>>()?;
                let destination = self.result_register(target);
                self.emit(
                    MirInstruction::ConstructRecord {
                        destination,
                        type_id: *type_id,
                        expected: expected.clone(),
                        variant: variant.clone(),
                        fields,
                    },
                    *span,
                );
            }
            HirExpression::ConstructTupleVariant {
                type_id,
                expected,
                variant,
                fields,
                span,
            } => {
                let fields = fields
                    .iter()
                    .map(|value| self.expression(value))
                    .collect::<Result<_, _>>()?;
                let destination = self.result_register(target);
                self.emit(
                    MirInstruction::ConstructTupleVariant {
                        destination,
                        type_id: *type_id,
                        expected: expected.clone(),
                        variant: variant.clone(),
                        fields,
                    },
                    *span,
                );
            }
            HirExpression::ConstructUnitVariant {
                type_id,
                expected,
                variant,
                span,
            } => {
                let destination = self.result_register(target);
                self.emit(
                    MirInstruction::ConstructUnitVariant {
                        destination,
                        type_id: *type_id,
                        expected: expected.clone(),
                        variant: variant.clone(),
                    },
                    *span,
                );
            }
            HirExpression::Tuple {
                elements,
                expected,
                span,
            } => {
                let elements = elements
                    .iter()
                    .map(|element| self.expression(element))
                    .collect::<Result<Vec<_>, _>>()?;
                let destination = self.result_register(target);
                self.emit(
                    MirInstruction::BuildTuple {
                        expected: expected.clone(),
                        destination,
                        elements,
                    },
                    *span,
                );
            }
            HirExpression::Array {
                expected,
                elements,
                repeat,
                span,
            } => {
                let elements = elements
                    .iter()
                    .map(|element| self.expression(element))
                    .collect::<Result<Vec<_>, _>>()?;
                let destination = self.result_register(target);
                if let Some(count) = repeat {
                    let count = self.expression(count)?;
                    self.emit(
                        MirInstruction::BuildRepeatArray {
                            expected: expected.clone(),
                            destination,
                            value: elements[0],
                            count,
                        },
                        *span,
                    );
                } else {
                    self.emit(
                        MirInstruction::BuildArray {
                            expected: expected.clone(),
                            destination,
                            elements,
                        },
                        *span,
                    );
                }
            }
            HirExpression::Range { start, end, span } => {
                let start = self.expression(start)?;
                let end = self.expression(end)?;
                let destination = self.result_register(target);
                self.emit(
                    MirInstruction::BuildRange {
                        destination,
                        start,
                        end,
                    },
                    *span,
                );
            }
            HirExpression::OptionNone { item_type, span } => {
                let destination = self.result_register(target);
                self.emit(
                    MirInstruction::BuildOptionNone {
                        destination,
                        item_type: item_type.clone(),
                    },
                    *span,
                );
            }
            HirExpression::OptionSome {
                value,
                item_type,
                span,
            } => {
                let source = self.expression(value)?;
                let destination = self.result_register(target);
                self.emit(
                    MirInstruction::BuildOptionSome {
                        destination,
                        source,
                        item_type: item_type.clone(),
                    },
                    *span,
                );
            }
            HirExpression::ResultOk {
                value,
                result_type,
                span,
            } => {
                let source = self.expression(value)?;
                let destination = self.result_register(target);
                self.emit(
                    MirInstruction::BuildResultOk {
                        destination,
                        source,
                        result_type: result_type.clone(),
                    },
                    *span,
                );
            }
            HirExpression::ResultErr {
                value,
                result_type,
                span,
            } => {
                let source = self.expression(value)?;
                let destination = self.result_register(target);
                self.emit(
                    MirInstruction::BuildResultErr {
                        destination,
                        source,
                        result_type: result_type.clone(),
                    },
                    *span,
                );
            }
            HirExpression::Try { operand, span } => {
                let source = self.expression(operand)?;
                let destination = self.result_register(target);
                self.emit(
                    MirInstruction::TryResult {
                        destination,
                        source,
                    },
                    *span,
                );
            }
            HirExpression::Match { value, arms, span } => {
                self.match_expression(value, arms, *span, target)?;
            }
            HirExpression::If {
                condition,
                then_branch,
                else_branch,
                span,
            } => {
                self.if_expression(
                    condition,
                    then_branch,
                    else_branch.as_deref(),
                    *span,
                    target,
                )?;
            }
            HirExpression::Block { statements, span } => {
                self.statements(statements, target, *span)?;
            }
        }
        Ok(())
    }

    fn register(&mut self) -> Register {
        let register = self.register_count;
        self.register_count += 1;
        register
    }

    fn block(&mut self) -> BlockId {
        let block = self.blocks.len();
        self.blocks.push(BasicBlock {
            instructions: Vec::new(),
            terminator: None,
        });
        block
    }

    fn emit(&mut self, instruction: MirInstruction, span: Span) {
        if self.is_open() {
            // Link at the access, so an untaken branch may mention a later initializer.
            let root = match &instruction {
                MirInstruction::TakeLocal { local, .. }
                | MirInstruction::StoreLocal { local, .. }
                | MirInstruction::BorrowLocal { local, .. } => Some(*local),
                MirInstruction::TakePlace { place, .. }
                | MirInstruction::StorePlace { place, .. }
                | MirInstruction::BorrowPlace { place, .. } => Some(place.local),
                _ => None,
            };
            if let Some(local) = root
                && let Some(&slot) = self.module_aliases.get(&local)
            {
                self.blocks[self.current]
                    .instructions
                    .push(SpannedInstruction {
                        instruction: MirInstruction::BindModuleLocal { local, slot },
                        span,
                    });
            }
            self.blocks[self.current]
                .instructions
                .push(SpannedInstruction { instruction, span });
        }
    }

    fn terminate(&mut self, terminator: MirTerminator, span: Span) {
        if self.is_open() {
            self.blocks[self.current].terminator = Some(SpannedTerminator { terminator, span });
        }
    }

    fn is_open(&self) -> bool {
        self.blocks[self.current].terminator.is_none()
    }
}
