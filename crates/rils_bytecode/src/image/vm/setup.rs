//! VM initialization, module-slot materialization, and linked type preparation.

use std::{cell::RefCell, rc::Rc};

use super::*;
use crate::image::{
    borrow::{ModuleSlot, ModuleSlotOrigin, ModuleSlots},
    bridge,
    instance::LinkedBytecodeInner,
    raw_ops,
    vm_stack::VmStack,
};

impl VmState {
    pub(in crate::image) fn new(
        module_slots: Option<ModuleSlots>,
        limits: crate::ExecutionLimits,
    ) -> Self {
        Self {
            stack: VmStack::new(),
            frames: Vec::new(),
            module_slots,
            steps: 0,
            max_steps: limits.max_steps,
            max_call_depth: limits.max_call_depth,
            root_is_module_entry: false,
        }
    }
}

impl<'a> VirtualMachine<'a> {
    pub(in crate::image) fn from_linked(
        linked: &'a Rc<LinkedBytecodeInner>,
        state: &'a mut VmState,
    ) -> Self {
        Self { linked, state }
    }

    pub(in crate::image) fn run_entry(&mut self) -> Result<Value, BytecodeError> {
        if !self.linked.module.executable {
            return Err(BytecodeError::new(
                "a library without an execution entry cannot run; select a script or a library with `fn main()`",
                Span::default(),
            ));
        }
        let data_len = self.linked.module.data.len();
        if let Some(slots) = self.state.module_slots.as_ref() {
            let mut borrow = slots.borrow_mut();
            if borrow.len() > data_len {
                borrow.truncate(data_len);
            }
        }
        let entry_index = self.linked.module.entry;
        self.state.steps = 0;
        self.state.root_is_module_entry = true;
        self.unwind_to(0);
        self.push_value_call(
            entry_index,
            Vec::new(),
            &[],
            ReturnAction::Complete,
            Span::default(),
        )?;
        self.run_until_depth(0)
    }

    pub(in crate::image) fn run_function(
        &mut self,
        function: usize,
        arguments: Vec<Value>,
    ) -> Result<Value, BytecodeError> {
        let callee = self.linked.module.functions.get(function).ok_or_else(|| {
            BytecodeError::new("function index is out of bounds", Span::default())
        })?;
        let span = callee.span;
        self.state.steps = 0;
        self.state.root_is_module_entry = false;
        self.unwind_to(0);
        self.push_value_call(function, arguments, &[], ReturnAction::Complete, span)?;
        self.run_until_depth(0)
    }
}

pub(in crate::image) fn materialize_module_slots(
    linked: &Rc<LinkedBytecodeInner>,
) -> Result<Option<ModuleSlots>, BytecodeError> {
    if linked.module.data.is_empty() {
        return Ok(None);
    }
    let mut slots = Vec::with_capacity(linked.module.data.len());
    for item in &linked.module.data {
        let value = rils_execution::constant_data::materialize(
            &item.value,
            &item.ty,
            &linked.native_context,
        )
        .map_err(|msg| BytecodeError::new(msg, Span::default()))?;
        let layout_id = linked.layout_table.layout_id(&item.ty).ok_or_else(|| {
            BytecodeError::new(
                format!("missing layout for module data slot type `{}`", item.ty),
                Span::default(),
            )
        })?;
        let origin = if item.constant {
            ModuleSlotOrigin::Constant
        } else {
            ModuleSlotOrigin::Static
        };
        let ms = ModuleSlot::new_uninitialized(
            layout_id,
            Rc::clone(&linked.layout_table),
            item.mutable,
            origin,
            Span::default(),
        )?;
        unsafe {
            bridge::value_to_slot(value, ms.data.as_ptr(), layout_id, linked)
                .map_err(|msg| BytecodeError::new(msg, Span::default()))?;
        }
        let drop_bits = linked.layout_table.get(layout_id).drop_bits;
        if drop_bits > 0 {
            unsafe { raw_ops::bits_set_range(ms.drop_flags_ptr(), 0, drop_bits) };
        }
        ms.initialized.set(true);
        slots.push(Some(ms));
    }
    Ok(Some(Rc::new(RefCell::new(slots))))
}

pub(in crate::image) fn prepare_linked_types<'a>(
    module: &'a BytecodeModule,
    host: &BytecodeHost,
) -> Result<
    (
        std::borrow::Cow<'a, [RuntimeType]>,
        crate::runtime_builtins::NativeOwnedContext,
    ),
    BytecodeError,
> {
    register_type_traits(module)?;
    let mut native_context = host.declarations.clone();
    let linked_types = extend_module_types(&mut native_context, module)?;
    validate_copy_types(module, &native_context)?;
    Ok((linked_types, native_context))
}

fn register_type_traits(module: &BytecodeModule) -> Result<(), BytecodeError> {
    let targets = super::super::copy_targets::targets(module)?;
    for ty in &module.types {
        let (name, policy, implemented_traits) = match ty {
            RuntimeType::Struct(definition) => (
                &definition.name,
                &definition.copy_policy,
                &definition.implemented_traits,
            ),
            RuntimeType::Enum(definition) => (
                &definition.name,
                &definition.copy_policy,
                &definition.implemented_traits,
            ),
        };
        let applicable = targets
            .iter()
            .filter(
                |target| matches!(target, Type::Named { name: target_name, .. } if target_name == name),
            )
            .cloned()
            .collect::<HashSet<_>>();
        let builtin_copy = rils_builtins::native_implements(name, "Copy");
        if let Some(builtin) = rils_builtins::builtin(name) {
            let mut traits = implemented_traits.borrow_mut();
            for implementation in builtin.trait_impls {
                if implementation.requirements.is_empty() {
                    traits.insert(implementation.trait_name.to_owned());
                }
            }
        }
        *policy.borrow_mut() = if builtin_copy || applicable.iter().any(|ty| !ty.is_concrete_type())
        {
            rils_execution::value::copy_policy::CopyPolicy::Nominal
        } else {
            rils_execution::value::copy_policy::CopyPolicy::Instances(applicable)
        };
    }
    for implementation in &module.trait_implementations {
        if !matches!(implementation.trait_name.as_str(), "Eq" | "Hash" | "Copy") {
            continue;
        }
        let target = super::super::copy_targets::target(
            module,
            &implementation.target,
            &implementation.trait_name,
        )?;
        let Type::Named {
            name: target_name,
            arguments,
        } = &target
        else {
            continue;
        };
        for ty in &module.types {
            match ty {
                RuntimeType::Struct(definition) if &definition.name == target_name => {
                    if !arguments.is_empty() && target.is_concrete_type() {
                        definition
                            .trait_instances
                            .borrow_mut()
                            .insert((target.clone(), implementation.trait_name.clone()));
                    } else {
                        definition
                            .implemented_traits
                            .borrow_mut()
                            .insert(implementation.trait_name.clone());
                    }
                }
                RuntimeType::Enum(definition) if &definition.name == target_name => {
                    if !arguments.is_empty() && target.is_concrete_type() {
                        definition
                            .trait_instances
                            .borrow_mut()
                            .insert((target.clone(), implementation.trait_name.clone()));
                    } else {
                        definition
                            .implemented_traits
                            .borrow_mut()
                            .insert(implementation.trait_name.clone());
                    }
                }
                _ => {}
            }
        }
    }
    Ok(())
}

fn extend_module_types<'a>(
    context: &mut crate::runtime_builtins::NativeOwnedContext,
    module: &'a BytecodeModule,
) -> Result<std::borrow::Cow<'a, [RuntimeType]>, BytecodeError> {
    let mut linked = std::borrow::Cow::Borrowed(module.types.as_slice());
    for (index, definition) in module.types.iter().enumerate() {
        match definition {
            RuntimeType::Struct(definition) => {
                if let Some(existing) = context
                    .structs
                    .iter_mut()
                    .find(|existing| existing.name == definition.name)
                {
                    *existing = definition.clone();
                } else {
                    context.structs.push(definition.clone());
                }
            }
            RuntimeType::Enum(definition) => {
                if let Some(existing) = context
                    .enums
                    .iter_mut()
                    .find(|existing| existing.name == definition.name)
                {
                    *existing = if existing.host_definition.is_some() {
                        let host = Rc::new(
                            rils_execution::value::host_declarations::link_enum_declaration(
                                definition, existing,
                            )
                            .map_err(|message| BytecodeError::new(message, Span::default()))?,
                        );
                        linked.to_mut()[index] = RuntimeType::Enum(host.clone());
                        host
                    } else {
                        definition.clone()
                    };
                } else {
                    context.enums.push(definition.clone());
                }
            }
        }
    }
    Ok(linked)
}

fn validate_copy_types(
    module: &BytecodeModule,
    context: &crate::runtime_builtins::NativeOwnedContext,
) -> Result<(), BytecodeError> {
    for ty in super::super::copy_targets::targets(module)? {
        if !context.type_is_copy(&ty) {
            return Err(BytecodeError::new(
                format!("`{ty}` cannot implement Copy because it contains non-Copy fields"),
                Span::default(),
            ));
        }
    }
    Ok(())
}
