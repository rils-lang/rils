//! Remove uninstantiated templates and compact executable function identities.

use super::*;

pub(super) fn compact(
    mut functions: Vec<(FunctionId, HirFunction)>,
    iterators: &mut HashMap<String, HirIteratorMethods>,
    implementations: &mut [HirTraitImplementation],
) -> Result<Vec<HirFunction>, CompileError> {
    functions.sort_by_key(|(id, _)| *id);
    let indices = functions
        .iter()
        .enumerate()
        .map(|(index, (id, _))| (*id, index))
        .collect::<HashMap<_, _>>();
    let visitor = Remap(&indices);
    for (_, function) in &mut functions {
        visitor.statements(&mut function.statements)?;
    }
    for methods in iterators.values_mut() {
        for id in [&mut methods.into_iter, &mut methods.next]
            .into_iter()
            .flatten()
        {
            visitor.id(id, Span::default())?;
        }
    }
    for implementation in implementations {
        for id in implementation.methods.values_mut() {
            visitor.id(id, Span::default())?;
        }
        for (_, id) in &mut implementation.generic_methods {
            visitor.id(id, Span::default())?;
        }
    }
    Ok(functions
        .into_iter()
        .map(|(_, function)| function)
        .collect())
}

pub(super) fn compact_mixed(
    mut functions: Vec<(FunctionId, crate::incremental::LoweredFunction)>,
    iterators: &mut HashMap<String, HirIteratorMethods>,
    implementations: &mut [HirTraitImplementation],
) -> Result<(Vec<crate::incremental::LoweredFunction>, Vec<FunctionId>), CompileError> {
    functions.sort_by_key(|(id, _)| *id);
    let dense_to_raw: Vec<FunctionId> = functions.iter().map(|(id, _)| *id).collect();
    let indices = functions
        .iter()
        .enumerate()
        .map(|(index, (id, _))| (*id, index))
        .collect::<HashMap<_, _>>();
    let visitor = Remap(&indices);
    for (_, function) in &mut functions {
        match function {
            crate::incremental::LoweredFunction::Hir(hir_fn) => {
                visitor.statements(&mut hir_fn.statements)?;
            }
            crate::incremental::LoweredFunction::CachedMir(mir_fn) => {
                crate::incremental::remap_mir_function_ids_strict(mir_fn, &indices)?;
            }
        }
    }
    for methods in iterators.values_mut() {
        for id in [&mut methods.into_iter, &mut methods.next]
            .into_iter()
            .flatten()
        {
            visitor.id(id, Span::default())?;
        }
    }
    for implementation in implementations {
        for id in implementation.methods.values_mut() {
            visitor.id(id, Span::default())?;
        }
        for (_, id) in &mut implementation.generic_methods {
            visitor.id(id, Span::default())?;
        }
    }
    Ok((
        functions
            .into_iter()
            .map(|(_, function)| function)
            .collect(),
        dense_to_raw,
    ))
}

struct Remap<'a>(&'a HashMap<FunctionId, FunctionId>);
impl Remap<'_> {
    fn id(&self, id: &mut FunctionId, span: Span) -> Result<(), CompileError> {
        *id = *self.0.get(id).ok_or_else(|| {
            CompileError::unsupported("generic function requires concrete type arguments", span)
        })?;
        Ok(())
    }
    fn statements(&self, statements: &mut [HirStatement]) -> Result<(), CompileError> {
        for statement in statements {
            match statement {
                HirStatement::DefineFunction { function, span, .. } => self.id(function, *span)?,
                HirStatement::Let { initializer, .. } => self.expression(initializer)?,
                HirStatement::LetPattern(let_pattern) => {
                    self.expression(&mut let_pattern.initializer)?;
                    if let Some(else_branch) = &mut let_pattern.else_branch {
                        self.statements(else_branch)?;
                    }
                }
                HirStatement::Expression { expression, .. } => self.expression(expression)?,
                HirStatement::While {
                    condition, body, ..
                } => {
                    self.expression(condition)?;
                    self.statements(body)?;
                }
                HirStatement::For { iterable, body, .. } => {
                    self.expression(iterable)?;
                    self.statements(body)?;
                }
                HirStatement::Loop { body, .. } => self.statements(body)?,
                HirStatement::Return { value, .. } | HirStatement::Break { value, .. } => {
                    if let Some(value) = value {
                        self.expression(value)?;
                    }
                }
                HirStatement::Continue { .. } | HirStatement::DropLocal { .. } => {}
            }
        }
        Ok(())
    }
    fn projections(&self, projections: &mut [HirProjection]) -> Result<(), CompileError> {
        for projection in projections {
            if let HirProjection::Index(index) = projection {
                self.expression(index)?;
            }
        }
        Ok(())
    }
    fn expressions(&self, expressions: &mut [HirExpression]) -> Result<(), CompileError> {
        for expression in expressions {
            self.expression(expression)?;
        }
        Ok(())
    }
    fn expression(&self, expression: &mut HirExpression) -> Result<(), CompileError> {
        use HirExpression::*;
        match expression {
            Function { function, span } | CreateClosure { function, span, .. } => {
                self.id(function, *span)?
            }
            Call {
                function,
                arguments,
                span,
            } => {
                self.id(function, *span)?;
                self.expressions(arguments)?;
            }
            BindMethod {
                function,
                receiver,
                span,
            } => {
                self.id(function, *span)?;
                self.expression(receiver)?;
            }
            BorrowTemporary { value, .. }
            | Assign { value, .. }
            | IntoIterator { value, .. }
            | OptionSome { value, .. }
            | ResultOk { value, .. }
            | ResultErr { value, .. } => self.expression(value)?,
            Reborrow { reference, .. } => self.expression(reference)?,
            ProjectTemporary {
                owner, projections, ..
            } => {
                self.expression(owner)?;
                self.projections(projections)?;
            }
            Place { place, .. } | BorrowPlace { place, .. } => {
                self.projections(&mut place.projections)?
            }
            AssignPlace { place, value, .. } => {
                self.projections(&mut place.projections)?;
                self.expression(value)?;
            }
            AssignDereference {
                reference, value, ..
            } => {
                self.expression(reference)?;
                self.expression(value)?;
            }
            Unary { operand, .. } | Cast { operand, .. } | Try { operand, .. } => {
                self.expression(operand)?
            }
            Binary { left, right, .. } | Logical { left, right, .. } => {
                self.expression(left)?;
                self.expression(right)?;
            }
            CallValue {
                callee, arguments, ..
            } => {
                self.expression(callee)?;
                self.expressions(arguments)?;
            }
            CallImport { arguments, .. } | CallNative { arguments, .. } => {
                self.expressions(arguments)?
            }
            ConstructRecord { fields, .. } => {
                for (_, value) in fields {
                    self.expression(value)?;
                }
            }
            ConstructTupleVariant { fields, .. } => self.expressions(fields)?,
            Tuple { elements, .. } => self.expressions(elements)?,
            Array {
                elements, repeat, ..
            } => {
                self.expressions(elements)?;
                if let Some(value) = repeat {
                    self.expression(value)?;
                }
            }
            Range { start, end, .. } => {
                self.expression(start)?;
                self.expression(end)?;
            }
            Match { value, arms, .. } => {
                self.expression(value)?;
                for arm in arms {
                    self.expression(&mut arm.expression)?;
                }
            }
            If {
                condition,
                then_branch,
                else_branch,
                ..
            } => {
                self.expression(condition)?;
                self.statements(then_branch)?;
                if let Some(value) = else_branch {
                    self.expression(value)?;
                }
            }
            Block { statements, .. } => self.statements(statements)?,
            Literal { .. }
            | Local { .. }
            | BorrowLocal { .. }
            | ConstructUnitVariant { .. }
            | OptionNone { .. } => {}
        }
        Ok(())
    }
}
