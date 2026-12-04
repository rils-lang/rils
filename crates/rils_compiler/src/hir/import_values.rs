//! Preserve capability imports when a host function is used as a value.
use super::*;

pub(super) type ImportFunctionInstances = HashMap<(String, Type, String, Type), FunctionId>;

impl FunctionLowerer<'_> {
    pub(super) fn host_function_value(
        &self,
        path: &str,
        expression: &Expr,
    ) -> Result<HirExpression, CompileError> {
        let span = expression.span();
        let candidates = self.host_function_candidates(path).ok_or_else(|| {
            CompileError::new(format!("host function `{path}` has no declaration"), span)
        })?;
        let expected = self
            .expression_type(expression)
            .map(|ty| self.resolved_signature_type(&ty))
            .filter(|ty| {
                matches!(
                    ty,
                    Type::Function {
                        parameters: Some(_),
                        ..
                    }
                ) && ty.is_concrete_type()
            });
        let matching = candidates
            .iter()
            .filter(|candidate| {
                expected
                    .as_ref()
                    .is_none_or(|expected| candidate.signature.as_type() == *expected)
            })
            .collect::<Vec<_>>();
        let [selected] = matching.as_slice() else {
            let reason = if matching.is_empty() {
                "no matching"
            } else {
                "ambiguous"
            };
            return Err(CompileError::new(
                format!(
                    "{reason} host function value `{path}`; add a concrete function type annotation\navailable candidates:\n{}",
                    format_host_candidates(candidates)
                ),
                span,
            ));
        };
        self.import_function_value(
            &selected.name,
            &selected.signature,
            &selected.capability,
            expression,
        )
    }

    pub(super) fn import_function_value(
        &self,
        name: &str,
        declared: &FunctionSignature,
        capability: &str,
        expression: &Expr,
    ) -> Result<HirExpression, CompileError> {
        let span = expression.span();
        let signature = self
            .expression_type(expression)
            .map(|ty| self.resolved_signature_type(&ty))
            .filter(|ty| {
                matches!(
                    ty,
                    Type::Function {
                        parameters: Some(_),
                        ..
                    }
                ) && ty.is_concrete_type()
            })
            .unwrap_or_else(|| declared.as_type());
        let Type::Function {
            parameters: Some(parameters),
            return_type,
        } = &signature
        else {
            return Err(CompileError::new(
                format!(
                    "imported function value `{name}` requires a concrete, fixed signature; add a function type annotation"
                ),
                span,
            ));
        };
        if !signature.is_concrete_type() {
            return Err(CompileError::new(
                format!("cannot infer the complete imported function value signature for `{name}`"),
                span,
            ));
        }
        if declared
            .parameters
            .as_ref()
            .is_some_and(|expected| expected != parameters)
            || declared.return_type != **return_type
        {
            return Err(CompileError::new(
                format!(
                    "imported function value `{name}` has signature `{}`, expected `{signature}`",
                    declared.as_type()
                ),
                span,
            ));
        }
        let function =
            self.ensure_import_function_value(name, declared, capability, &signature, span)?;
        Ok(HirExpression::Function { function, span })
    }

    pub(super) fn ensure_import_function_value(
        &self,
        name: &str,
        declared: &FunctionSignature,
        capability: &str,
        signature: &Type,
        span: Span,
    ) -> Result<FunctionId, CompileError> {
        let Type::Function {
            parameters: Some(parameters),
            ..
        } = signature
        else {
            return Err(CompileError::new(
                "imported function value requires a fixed signature",
                span,
            ));
        };
        let key = (
            name.to_owned(),
            declared.as_type(),
            capability.to_owned(),
            signature.clone(),
        );
        if let Some(function) = self.generated.import_instances.borrow().get(&key).copied() {
            return Ok(function);
        }
        let body = HirExpression::CallImport {
            name: name.to_owned(),
            signature: declared.clone(),
            capability: capability.to_owned(),
            arguments: (0..parameters.len())
                .map(|local| HirExpression::Local { local, span })
                .collect(),
            span,
        };
        let function = self.emit_function_value(
            format!("<import {name}: {signature}>"),
            signature,
            vec![None; parameters.len()],
            body,
            span,
        );
        self.generated
            .import_instances
            .borrow_mut()
            .insert(key, function);
        self.generated.import_records.borrow_mut().insert(
            function,
            (
                name.to_owned(),
                declared.clone(),
                capability.to_owned(),
                signature.clone(),
            ),
        );
        Ok(function)
    }
}
