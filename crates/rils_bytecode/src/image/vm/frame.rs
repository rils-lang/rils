use super::*;

impl Frame {
    pub(super) fn new(
        function: usize,
        callee: &BytecodeFunction,
        arguments: Vec<Value>,
        captures: &[StorageRef],
        return_action: ReturnAction,
        mut type_bindings: HashMap<String, Type>,
    ) -> Self {
        type_bindings.extend(returns::resolve_type_bindings(callee, arguments.iter()));
        let return_type = callee
            .return_type
            .as_ref()
            .map(|ty| ty.substitute(&type_bindings));
        let scalar_slots = callee
            .scalar_plan
            .as_ref()
            .and_then(|plan| plan.frame(callee, &arguments));
        let (registers, locals) = if scalar_slots.is_some() {
            (Vec::new(), Vec::new())
        } else {
            let mut locals = new_local_storage(callee);
            for (local, capture) in locals.iter_mut().zip(captures) {
                *local = capture.clone();
            }
            for (local, argument) in locals.iter().skip(callee.capture_count).zip(arguments) {
                local.borrow_mut().initialize(argument);
            }
            (vec![None; callee.register_count], locals)
        };
        Self {
            function,
            scalar_slots,
            registers,
            locals,
            instruction: 0,
            return_action,
            return_type,
            type_bindings,
        }
    }
}
