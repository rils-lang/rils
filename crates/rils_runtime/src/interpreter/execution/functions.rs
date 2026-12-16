//! Install a script function with the lexical scope of its declaration.
use super::*;

impl Interpreter {
    pub(super) fn declare_function(
        &mut self,
        statement: &Stmt,
        environment: &EnvironmentRef,
        signature_environment: EnvironmentRef,
    ) -> Result<Flow, RuntimeError> {
        let Stmt::Function {
            name,
            generic_parameters,
            parameters,
            return_type,
            body,
            ..
        } = statement
        else {
            unreachable!()
        };

        if environment.borrow().has_visible_reference() {
            return Err(RuntimeError::new(
                "functions cannot capture local references",
                body.span,
            ));
        }

        signature_environment
            .borrow_mut()
            .set_generic_bounds(generic_parameters);
        let mut parameters = parameters.clone();
        for parameter in &mut parameters {
            if let Some(annotation) = &parameter.type_annotation {
                parameter.type_annotation = Some(expand_source_type(
                    annotation,
                    &signature_environment,
                    parameter.span,
                )?);
            }
        }
        let return_type = return_type
            .as_ref()
            .map(|ty| expand_source_type(ty, &signature_environment, body.span))
            .transpose()?;
        let function_body = Rc::new(body.clone());
        let semantic_expression_ids = self
            .semantic_expression_ids
            .as_ref()
            .map(|ids| Rc::new(ids.for_cloned_block(body, &function_body)));
        let semantic_pattern_ids = self
            .semantic_pattern_ids
            .as_ref()
            .map(|ids| Rc::new(ids.for_cloned_block(body, &function_body)));
        let function = Value::from_callable(Rc::new(UserFunction {
            invocation: Default::default(),
            owner_type: None,
            owner_parameter_count: 0,
            name: name.clone(),
            generic_parameters: generic_parameters.clone(),
            parameters,
            return_type,
            body: function_body,
            closure: signature_environment,
            semantic_expression_ids,
            semantic_pattern_ids,
            typeck_results: self.typeck_results.clone(),
        }));
        let mut environment = environment.borrow_mut();
        environment.mark_captured_by_function();
        environment.define(name.clone(), function, false, None);
        Ok(Flow::Value(Value::from(
            rils_execution::value::native_unit(),
        )))
    }
}
