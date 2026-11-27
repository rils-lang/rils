use super::*;
use std::ops::{Index, IndexMut};

/// Bytecode operands retain their logical indices; only managed slots occupy this bank.
pub(in crate::image) struct Bank<T> {
    values: Vec<T>,
    map: Option<Rc<[u32]>>,
}

impl<T> Bank<T> {
    fn new(len: usize, map: Option<&Rc<[u32]>>, mut make: impl FnMut(usize) -> T) -> Self {
        let values = match map {
            Some(map) => map
                .iter()
                .enumerate()
                .filter(|&(_, n)| *n != scalar::NO_SLOT)
                .map(|(i, _)| make(i))
                .collect(),
            None => (0..len).map(make).collect(),
        };
        Self {
            values,
            map: map.cloned(),
        }
    }

    fn physical(&self, index: usize) -> usize {
        self.map.as_ref().map_or(index, |map| map[index] as usize)
    }
}

impl<T> Index<usize> for Bank<T> {
    type Output = T;
    fn index(&self, index: usize) -> &T {
        &self.values[self.physical(index)]
    }
}

impl<T> IndexMut<usize> for Bank<T> {
    fn index_mut(&mut self, index: usize) -> &mut T {
        let index = self.physical(index);
        &mut self.values[index]
    }
}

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
            .and_then(|plan| plan.frame(&arguments));
        let plan = callee
            .scalar_plan
            .as_deref()
            .filter(|_| scalar_slots.is_some());
        let registers = Bank::new(
            callee.register_count,
            plan.map(|p| &p.managed_registers),
            |_| None,
        );
        let locals = Bank::new(callee.local_count, plan.map(|p| &p.managed_locals), |i| {
            captures.get(i).cloned().unwrap_or_else(|| {
                Rc::new(RefCell::new(StorageSlot::uninitialized(
                    callee.local_mutability[i],
                )))
            })
        });
        for (i, argument) in arguments.into_iter().enumerate() {
            let local = callee.capture_count + i;
            if plan.is_none_or(|p| p.managed_locals[local] != scalar::NO_SLOT) {
                locals[local].borrow_mut().initialize(argument);
            }
        }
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
