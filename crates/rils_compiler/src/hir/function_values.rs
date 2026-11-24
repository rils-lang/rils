//! Ordinary function wrappers shared by native and capability import values.
use super::*;

impl FunctionLowerer<'_> {
    pub(super) fn emit_function_value(
        &self,
        name: String,
        signature: &Type,
        parameter_capabilities: Vec<Option<rils_frontend::semantic::CallableKind>>,
        mut body: HirExpression,
        span: Span,
    ) -> FunctionId {
        let Type::Function {
            parameters: Some(parameters),
            return_type,
        } = signature
        else {
            unreachable!("function value signature was checked");
        };
        self.remember_concrete_type(signature);
        let function = self.generated.next_id.get();
        self.generated.next_id.set(function + 1);
        if rils_frontend::semantic::requires_storage_declaration(return_type) {
            body = HirExpression::ApplyStorage {
                value: Box::new(body),
                expected: *return_type.clone(),
                span,
            };
        }
        let count = parameters.len();
        self.generated.functions.borrow_mut().push((
            function,
            HirFunction {
                module_locals: HashMap::new(),
                capability: rils_frontend::semantic::CallableKind::Shared,
                parameter_capabilities,
                name,
                exported: false,
                parameter_count: count,
                parameter_types: parameters.iter().cloned().map(Some).collect(),
                return_type: Some(*return_type.clone()),
                capture_count: 0,
                local_count: count,
                local_mutability: vec![false; count],
                statements: vec![HirStatement::Return {
                    value: Some(body),
                    span,
                }],
                span,
            },
        ));
        function
    }
}
