use crate::{
    ast::{LogicalOp, UnaryOp},
    bytecode::CompileError,
    hir::{
        HirExpression, HirFunction, HirLiteral, HirProgram, HirProjection, HirStatement,
        HirTypeDefinition, LocalId, NumericBinaryKind,
    },
    source::Span,
    types::Type,
};

mod cleanup;
mod coerce;
mod control_flow;
mod ir;
mod patterns;
mod places;
mod results;
mod statements;

use cleanup::ScopeCleanup;
use results::ResultTarget;

pub use ir::*;

pub(crate) fn lower(program: HirProgram) -> Result<MirProgram, CompileError> {
    let function_signatures: Vec<(Vec<Type>, Type)> = program
        .functions
        .iter()
        .map(|function| {
            (
                function.parameter_types.clone(),
                function.return_type.clone(),
            )
        })
        .collect();
    let functions = program
        .functions
        .into_iter()
        .map(|function| {
            Builder::new(&program.module_slots, &program.types, &function_signatures)
                .function(function)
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

pub(crate) fn lower_mixed(
    functions: Vec<crate::incremental::LoweredFunction>,
    module_slots: &std::collections::HashMap<rils_frontend::DefId, usize>,
    types: &[HirTypeDefinition],
) -> Result<Vec<MirFunction>, CompileError> {
    let function_signatures: Vec<(Vec<Type>, Type)> = functions
        .iter()
        .map(crate::incremental::LoweredFunction::signature)
        .collect();
    functions
        .into_iter()
        .map(|function| match function {
            crate::incremental::LoweredFunction::Hir(hir_fn) => {
                Builder::new(module_slots, types, &function_signatures).function(hir_fn)
            }
            crate::incremental::LoweredFunction::CachedMir(mir_fn) => Ok(mir_fn),
        })
        .collect()
}

struct LoopContext {
    continue_block: BlockId,
    break_block: BlockId,
    result: ResultTarget,
    cleanup_depth: usize,
}

struct Builder<'a> {
    module_slots: &'a std::collections::HashMap<rils_frontend::DefId, usize>,
    types: &'a [HirTypeDefinition],
    function_signatures: &'a [(Vec<Type>, Type)],
    module_aliases: std::collections::HashMap<LocalId, usize>,
    captured_locals: Vec<bool>,
    blocks: Vec<BasicBlock>,
    current: BlockId,
    constants: Vec<HirLiteral>,
    register_types: Vec<Type>,
    unused_results: Vec<Vec<(Register, Type)>>,
    local_mutability: Vec<bool>,
    local_types: Vec<Type>,
    fn_return_type: Type,
    loops: Vec<LoopContext>,
    scope_cleanups: Vec<Vec<ScopeCleanup>>,
    pending_pattern_module_slots: std::collections::HashMap<LocalId, usize>,
}

impl<'a> Builder<'a> {
    fn new(
        module_slots: &'a std::collections::HashMap<rils_frontend::DefId, usize>,
        types: &'a [HirTypeDefinition],
        function_signatures: &'a [(Vec<Type>, Type)],
    ) -> Self {
        Self {
            module_slots,
            types,
            function_signatures,
            module_aliases: Default::default(),
            captured_locals: Vec::new(),
            blocks: vec![BasicBlock {
                instructions: Vec::new(),
                terminator: None,
            }],
            current: 0,
            constants: Vec::new(),
            register_types: Vec::new(),
            unused_results: Vec::new(),
            local_mutability: Vec::new(),
            local_types: Vec::new(),
            fn_return_type: Type::Unit,
            loops: Vec::new(),
            scope_cleanups: Vec::new(),
            pending_pattern_module_slots: Default::default(),
        }
    }

    fn function(mut self, function: HirFunction) -> Result<MirFunction, CompileError> {
        self.module_aliases = function
            .module_locals
            .into_iter()
            .map(|(slot, local)| (local, slot))
            .collect();
        self.local_mutability = function.local_mutability;
        self.local_types = function.local_types;
        self.captured_locals = vec![false; function.local_count];
        for &local in &function.captured_locals {
            if let Some(slot) = self.captured_locals.get_mut(local) {
                *slot = true;
            }
        }
        for slot in self.captured_locals.iter_mut().take(function.capture_count) {
            *slot = true;
        }
        self.fn_return_type = function.return_type.clone();
        debug_assert_eq!(self.local_mutability.len(), function.local_count);
        debug_assert_eq!(self.local_types.len(), function.local_count);

        for (parameter, annotation) in function.parameter_types.iter().enumerate() {
            if !matches!(annotation, Type::Option(_) | Type::Result(_, _)) {
                continue;
            }
            let local = function.capture_count + parameter;
            let source = self.register_typed(annotation.clone());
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
                },
                function.span,
            );
        }
        let result = self.register_typed(self.fn_return_type.clone());
        self.statements(
            &function.statements,
            ResultTarget::Register(result),
            function.span,
        )?;
        if self.is_open() {
            self.terminate(MirTerminator::Return(result), function.span);
        }
        for ty in &mut self.register_types {
            if *ty == Type::Unknown {
                *ty = Type::Unit;
            }
        }
        for ty in &mut self.local_types {
            if *ty == Type::Unknown {
                *ty = Type::Unit;
            }
        }
        Ok(MirFunction {
            capability: function.capability,
            parameter_capabilities: function.parameter_capabilities,
            name: function.name,
            exported: function.exported,
            blocks: self.blocks,
            constants: self.constants,
            register_count: self.register_types.len(),
            register_types: self.register_types,
            local_count: self.local_types.len(),
            local_mutability: self.local_mutability,
            local_types: self.local_types,
            parameter_count: function.parameter_count,
            parameter_types: function.parameter_types,
            return_type: function.return_type,
            capture_count: function.capture_count,
            captured_locals: function.captured_locals,
            span: function.span,
        })
    }

    fn function_type(&self, function: crate::hir::FunctionId) -> Type {
        let (parameters, return_type) = &self.function_signatures[function];
        Type::function(parameters.clone(), return_type.clone())
    }

    fn alloc_local(&mut self, mutable: bool, ty: Type) -> LocalId {
        let local = self.local_types.len();
        self.local_mutability.push(mutable);
        self.local_types.push(ty);
        self.captured_locals.push(false);
        local
    }

    fn register_typed(&mut self, ty: Type) -> Register {
        let register = self.register_types.len();
        self.register_types.push(ty);
        register
    }

    fn register_pending(&mut self) -> Register {
        self.register_typed(Type::Unknown)
    }

    fn hint_target_type(&mut self, target: ResultTarget, ty: &Type) {
        if let ResultTarget::Register(register) = target
            && self.register_types[register] == Type::Unknown
            && ty.is_concrete_type()
        {
            self.register_types[register] = ty.clone();
        }
    }

    fn dereference_operand(
        &mut self,
        expression: &HirExpression,
    ) -> Result<Register, CompileError> {
        if let HirExpression::Unary {
            operator: UnaryOp::Dereference,
            operand,
            span,
            ..
        } = expression
        {
            let source = self.dereference_operand(operand)?;
            let inner = match &self.register_types[source] {
                Type::Reference {
                    mutable: outer_mut,
                    inner,
                } => match inner.as_ref() {
                    Type::Reference {
                        mutable: inner_mut,
                        inner: leaf,
                    } => Type::Reference {
                        mutable: *outer_mut && *inner_mut,
                        inner: leaf.clone(),
                    },
                    other => other.clone(),
                },
                other => other.clone(),
            };
            let destination = self.register_typed(inner);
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
        let result = self.register_pending();
        self.expression_into(expression, ResultTarget::Register(result))?;
        Ok(result)
    }

    fn expression_into(
        &mut self,
        expression: &HirExpression,
        target: ResultTarget,
    ) -> Result<(), CompileError> {
        match expression {
            HirExpression::Literal { value, span } => {
                self.write_constant(target, value, *span);
            }
            HirExpression::Local { local, span } => {
                let ty = self.local_types[*local].clone();
                let local = *local;
                self.emit_into(target, ty, *span, |builder, destination| {
                    builder.emit(MirInstruction::TakeLocal { destination, local }, *span);
                });
            }
            HirExpression::Function { function, span } => {
                let ty = self.function_type(*function);
                let destination = self.result_register(target, ty);
                self.emit(
                    MirInstruction::LoadFunction {
                        destination,
                        function: *function,
                    },
                    *span,
                );
            }
            HirExpression::CreateClosure {
                function,
                captures,
                span,
            } => {
                let ty = self.function_type(*function);
                let destination = self.result_register(target, ty);
                self.emit(
                    MirInstruction::CreateClosure {
                        destination,
                        function: *function,
                        captures: captures.clone(),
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
                let (parameters, return_type) = &self.function_signatures[*function];
                let bound_ty = Type::function(
                    parameters.iter().skip(1).cloned().collect(),
                    return_type.clone(),
                );
                let destination = self.result_register(target, bound_ty);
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
                let ty = Type::Reference {
                    mutable: *mutable,
                    inner: Box::new(self.register_types[source].clone()),
                };
                let mutable = *mutable;
                self.emit_into(target, ty, *span, |builder, destination| {
                    builder.emit(
                        MirInstruction::BorrowTemporary {
                            destination,
                            source,
                            mutable,
                        },
                        *span,
                    );
                });
            }
            HirExpression::Reborrow {
                reference,
                mutable,
                span,
            } => {
                let (source, borrowed_mut_ref_slot) = match reference.as_ref() {
                    HirExpression::Local {
                        local,
                        span: local_span,
                    } if matches!(
                        self.local_types[*local],
                        Type::Reference { mutable: true, .. }
                    ) =>
                    {
                        let inner_ref = self.local_types[*local].clone();
                        let ptr = self.register_typed(Type::Reference {
                            mutable: false,
                            inner: Box::new(inner_ref),
                        });
                        self.emit(
                            MirInstruction::BorrowLocal {
                                destination: ptr,
                                local: *local,
                                mutable: false,
                            },
                            *local_span,
                        );
                        (ptr, true)
                    }
                    HirExpression::Place {
                        place,
                        span: place_span,
                    } => {
                        let (mir_place, place_ty) =
                            self.place(place.local, &place.projections, *place_span)?;
                        if !self.is_open() {
                            return Ok(());
                        }
                        if matches!(place_ty, Type::Reference { mutable: true, .. }) {
                            let ptr = self.register_typed(Type::Reference {
                                mutable: false,
                                inner: Box::new(place_ty),
                            });
                            let cleanup_place = mir_place.clone();
                            self.emit(
                                MirInstruction::BorrowPlace {
                                    destination: ptr,
                                    place: mir_place,
                                    mutable: false,
                                },
                                *place_span,
                            );
                            self.drop_place_indices(&cleanup_place, *place_span);
                            (ptr, true)
                        } else {
                            self.drop_place_indices(&mir_place, *place_span);
                            (self.dereference_operand(reference)?, false)
                        }
                    }
                    _ => (self.dereference_operand(reference)?, false),
                };
                let inner = match &self.register_types[source] {
                    Type::Reference { inner, .. } if borrowed_mut_ref_slot => {
                        match inner.as_ref() {
                            Type::Reference { inner: leaf, .. } => (**leaf).clone(),
                            other => other.clone(),
                        }
                    }
                    Type::Reference { inner, .. } => (**inner).clone(),
                    other => other.clone(),
                };
                let ty = Type::Reference {
                    mutable: *mutable,
                    inner: Box::new(inner),
                };
                let mutable = *mutable;
                self.emit_into(target, ty, *span, |builder, destination| {
                    builder.emit(
                        MirInstruction::Reborrow {
                            destination,
                            source,
                            mutable,
                        },
                        *span,
                    );
                });
            }
            HirExpression::Place { place, span } => {
                let (place, ty) = self.place(place.local, &place.projections, *span)?;
                if !self.is_open() {
                    return Ok(());
                }
                let cleanup_place = place.clone();
                self.emit_into(target, ty, *span, |builder, destination| {
                    builder.emit(MirInstruction::TakePlace { destination, place }, *span);
                });
                self.drop_place_indices(&cleanup_place, *span);
            }
            HirExpression::ProjectTemporary {
                owner,
                projections,
                borrow,
                span,
            } => self.project_temporary(owner, projections, *borrow, *span, target)?,
            HirExpression::Assign { local, value, span } => {
                let value = self.expression(value)?;
                let expected = self.local_types[*local].clone();
                let value = self.coerce_register(value, &expected, *span);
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
                let source = self.expression(value)?;
                if !self.is_open() {
                    return Ok(());
                }
                let (place, place_ty) = self.place(place.local, &place.projections, *span)?;
                if !self.is_open() {
                    return Ok(());
                }
                let source = self.coerce_register(source, &place_ty, *span);
                let cleanup_place = place.clone();
                self.emit(MirInstruction::StorePlace { place, source }, *span);
                self.drop_place_indices(&cleanup_place, *span);
                self.write_constant(target, &HirLiteral::Unit, *span);
            }
            HirExpression::AssignDereference {
                reference,
                value,
                span,
            } => {
                let value = self.expression(value)?;
                if !self.is_open() {
                    return Ok(());
                }
                let reference = self.expression(reference)?;
                if !self.is_open() {
                    return Ok(());
                }
                let value = if let Type::Reference { inner, .. } = &self.register_types[reference] {
                    let expected = (**inner).clone();
                    self.coerce_register(value, &expected, *span)
                } else {
                    value
                };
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
                let ty = Type::Reference {
                    mutable: *mutable,
                    inner: Box::new(self.local_types[*local].clone()),
                };
                let local = *local;
                let mutable = *mutable;
                self.emit_into(target, ty, *span, |builder, destination| {
                    builder.emit(
                        MirInstruction::BorrowLocal {
                            destination,
                            local,
                            mutable,
                        },
                        *span,
                    );
                });
            }
            HirExpression::BorrowPlace {
                place,
                mutable,
                span,
            } => {
                let (place, field_ty) = self.place(place.local, &place.projections, *span)?;
                if !self.is_open() {
                    return Ok(());
                }
                let ty = Type::Reference {
                    mutable: *mutable,
                    inner: Box::new(field_ty),
                };
                let mutable = *mutable;
                let cleanup_place = place.clone();
                self.emit_into(target, ty, *span, |builder, destination| {
                    builder.emit(
                        MirInstruction::BorrowPlace {
                            destination,
                            place,
                            mutable,
                        },
                        *span,
                    );
                });
                self.drop_place_indices(&cleanup_place, *span);
            }
            HirExpression::Unary {
                operator,
                operand,
                numeric,
                result_type,
                span,
            } => {
                let operand = if *operator == UnaryOp::Dereference {
                    self.dereference_operand(operand)?
                } else {
                    self.expression(operand)?
                };
                let destination = self.result_register(target, result_type.clone());
                if *operator == UnaryOp::Dereference {
                    self.emit(
                        MirInstruction::Dereference {
                            destination,
                            source: operand,
                        },
                        *span,
                    );
                } else if let Some(kind) = *numeric {
                    self.emit(
                        MirInstruction::NumericUnary {
                            destination,
                            operator: *operator,
                            operand,
                            kind,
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
                from,
                target: integer,
                span,
            } => {
                let source = self.expression(operand)?;
                let destination = self.result_register(target, Type::Integer(*integer));
                self.emit(
                    MirInstruction::Cast {
                        destination,
                        source,
                        from: *from,
                        target: *integer,
                    },
                    *span,
                );
            }
            HirExpression::Binary {
                left,
                operator,
                right,
                numeric,
                result_type,
                span,
            } => {
                let mut left = self.expression(left)?;
                let mut right = self.expression(right)?;
                if numeric.is_none() {
                    self.coerce_binary_operands(*operator, &mut left, &mut right, *span);
                }
                let destination = self.result_register(target, result_type.clone());
                match *numeric {
                    Some(NumericBinaryKind::Integer(integer)) => self.emit(
                        MirInstruction::IntegerBinary {
                            destination,
                            left,
                            operator: *operator,
                            right,
                            integer,
                        },
                        *span,
                    ),
                    Some(NumericBinaryKind::Float(float)) => self.emit(
                        MirInstruction::FloatBinary {
                            destination,
                            left,
                            operator: *operator,
                            right,
                            float,
                        },
                        *span,
                    ),
                    None => self.emit(
                        MirInstruction::Binary {
                            destination,
                            left,
                            operator: *operator,
                            right,
                        },
                        *span,
                    ),
                }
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
                let expected_params = self.function_signatures[*function].0.clone();
                let mut arguments = arguments
                    .iter()
                    .map(|argument| self.expression(argument))
                    .collect::<Result<Vec<_>, _>>()?;
                for (arg, expected) in arguments.iter_mut().zip(&expected_params) {
                    *arg = self.coerce_register(*arg, expected, *span);
                }
                let return_type = self.function_signatures[*function].1.clone();
                let function = *function;
                self.emit_into(target, return_type, *span, |builder, destination| {
                    builder.emit(
                        MirInstruction::Call {
                            destination,
                            function,
                            arguments,
                        },
                        *span,
                    );
                });
            }
            HirExpression::CallValue {
                callee,
                arguments,
                span,
            } => {
                let callee = self.expression(callee)?;
                let mut arguments = arguments
                    .iter()
                    .map(|argument| self.expression(argument))
                    .collect::<Result<Vec<_>, _>>()?;
                let (expected_params, return_type) = match &self.register_types[callee] {
                    Type::Function {
                        parameters,
                        return_type,
                    } => (parameters.clone(), (**return_type).clone()),
                    _ => (None, Type::Unit),
                };
                if let Some(params) = expected_params {
                    for (arg, expected) in arguments.iter_mut().zip(&params) {
                        *arg = self.coerce_register(*arg, expected, *span);
                    }
                }
                self.emit_into(target, return_type, *span, |builder, destination| {
                    builder.emit(
                        MirInstruction::CallValue {
                            destination,
                            callee,
                            arguments,
                        },
                        *span,
                    );
                });
            }
            HirExpression::CallImport {
                name,
                signature,
                capability,
                arguments,
                span,
            } => {
                let mut arguments = arguments
                    .iter()
                    .map(|argument| self.expression(argument))
                    .collect::<Result<Vec<_>, _>>()?;
                if let Some(params) = &signature.parameters {
                    for (arg, expected) in arguments.iter_mut().zip(params) {
                        *arg = self.coerce_register(*arg, expected, *span);
                    }
                } else if !arguments.is_empty()
                    && rils_builtins::builtin_function(name.as_str())
                        .and_then(|declaration| declaration.entry)
                        .is_some_and(|entry| entry.format == Some(0))
                {
                    arguments[0] = self.coerce_register(arguments[0], &Type::str_ref(), *span);
                }
                let name = name.clone();
                let signature = signature.clone();
                let capability = capability.clone();
                let return_type = signature.return_type.clone();
                self.emit_into(target, return_type, *span, |builder, destination| {
                    builder.emit(
                        MirInstruction::CallImport {
                            destination,
                            name,
                            signature,
                            capability,
                            arguments,
                        },
                        *span,
                    );
                });
            }
            HirExpression::CallNative {
                symbol,
                return_type,
                arguments,
                span,
            } => {
                let mut arguments = arguments
                    .iter()
                    .map(|argument| self.expression(argument))
                    .collect::<Result<Vec<_>, _>>()?;
                self.coerce_native_arguments(symbol, &mut arguments, *span);
                let parameter_types = arguments
                    .iter()
                    .map(|&arg| self.register_types[arg].clone())
                    .collect();
                let symbol = symbol.clone();
                let return_type = return_type.clone();
                self.emit_into(
                    target,
                    return_type.clone(),
                    *span,
                    |builder, destination| {
                        builder.emit(
                            MirInstruction::CallNative {
                                destination,
                                symbol,
                                parameter_types,
                                return_type,
                                arguments,
                            },
                            *span,
                        );
                    },
                );
            }
            HirExpression::IntoIterator {
                value,
                iterator_type,
                span,
            } => {
                let source = self.expression(value)?;
                let destination = self.result_register(target, iterator_type.clone());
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
                let mut fields: Vec<(String, Register)> = fields
                    .iter()
                    .map(|(name, value)| Ok((name.clone(), self.expression(value)?)))
                    .collect::<Result<_, CompileError>>()?;
                self.coerce_record_fields(
                    *type_id,
                    expected,
                    variant.as_deref(),
                    &mut fields,
                    *span,
                );
                let destination = self.result_register(target, expected.clone());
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
                let mut fields: Vec<Register> = fields
                    .iter()
                    .map(|value| self.expression(value))
                    .collect::<Result<_, _>>()?;
                self.coerce_tuple_variant_fields(*type_id, expected, variant, &mut fields, *span);
                let destination = self.result_register(target, expected.clone());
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
                let destination = self.result_register(target, expected.clone());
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
                let mut elements = elements
                    .iter()
                    .map(|element| self.expression(element))
                    .collect::<Result<Vec<_>, _>>()?;
                if let Type::Tuple(expected_elems) = expected {
                    for (elem, exp) in elements.iter_mut().zip(expected_elems) {
                        *elem = self.coerce_register(*elem, exp, *span);
                    }
                }
                let destination = self.result_register(target, expected.clone());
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
                let mut elements = elements
                    .iter()
                    .map(|element| self.expression(element))
                    .collect::<Result<Vec<_>, _>>()?;
                if let Type::Array { element: exp, .. } = expected {
                    for elem in &mut elements {
                        *elem = self.coerce_register(*elem, exp, *span);
                    }
                }
                let destination = self.result_register(target, expected.clone());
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
                let range_ty = Type::Named {
                    name: "Range".into(),
                    arguments: vec![self.register_types[start].clone()],
                };
                let destination = self.result_register(target, range_ty);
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
                let destination =
                    self.result_register(target, Type::Option(Box::new(item_type.clone())));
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
                let source = self.coerce_register(source, item_type, *span);
                let destination =
                    self.result_register(target, Type::Option(Box::new(item_type.clone())));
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
                let source = if let Type::Result(ok, _) = result_type {
                    self.coerce_register(source, ok, *span)
                } else {
                    source
                };
                let destination = self.result_register(target, result_type.clone());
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
                let source = if let Type::Result(_, err) = result_type {
                    self.coerce_register(source, err, *span)
                } else {
                    source
                };
                let destination = self.result_register(target, result_type.clone());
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
                let ok_ty = match &self.register_types[source] {
                    Type::Result(ok, _) => (**ok).clone(),
                    _ => Type::Unit,
                };
                let destination = self.result_register(target, ok_ty);
                self.emit(
                    MirInstruction::TryResult {
                        destination,
                        source,
                    },
                    *span,
                );
            }
            HirExpression::Match {
                value,
                scrutinee_type,
                arms,
                result_type,
                span,
            } => {
                self.hint_target_type(target, result_type);
                self.match_expression(value, scrutinee_type, arms, *span, target)?;
            }
            HirExpression::If {
                condition,
                then_branch,
                else_branch,
                result_type,
                span,
            } => {
                self.if_expression(
                    condition,
                    then_branch,
                    else_branch.as_deref(),
                    result_type,
                    *span,
                    target,
                )?;
            }
            HirExpression::Block {
                statements,
                result_type,
                span,
            } => {
                self.hint_target_type(target, result_type);
                self.statements(statements, target, *span)?;
            }
        }
        Ok(())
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
