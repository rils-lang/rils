//! Aggregate construction and declaration-driven owned storage conversion.

use super::*;

impl VirtualMachine<'_> {
    pub(super) fn execute_storage(
        &mut self,
        instruction: &Instruction,
        span: Span,
    ) -> Result<(), BytecodeError> {
        match *instruction {
            Instruction::BindModuleLocal { local, slot } => {
                let storage = self
                    .state
                    .module_slots
                    .as_ref()
                    .and_then(|slots| slots.get(slot))
                    .and_then(Option::as_ref)
                    .ok_or_else(|| {
                        BytecodeError::new("module binding accessed before initialization", span)
                    })?
                    .clone();
                self.frame_mut().locals[local] = storage;
            }
            Instruction::InitLocal {
                local,
                source,
                ref type_annotation,
                module_slot,
            } => {
                let mut value = self.take_register(source, span)?;
                if let Some(expected) = type_annotation {
                    value = self
                        .native_context
                        .storage()
                        .apply_declared(value, expected)
                        .map_err(|message| BytecodeError::new(message, span))?;
                }
                if let Some(slot) = module_slot {
                    let storage = self.frame().locals[local].clone();
                    let slots =
                        Rc::make_mut(self.state.module_slots.get_or_insert_with(Rc::default));
                    if slot >= slots.len() {
                        slots.resize_with(slot + 1, || None);
                    }
                    if slots[slot].is_some() {
                        return Err(BytecodeError::new(
                            "module binding already initialized",
                            span,
                        ));
                    }
                    slots[slot] = Some(storage);
                }
                self.frame().locals[local].borrow_mut().initialize(value);
            }
            Instruction::ApplyStorage {
                destination,
                source,
                ref expected,
            } => {
                let expected = expected.substitute(&self.frame().type_bindings);
                let value = self.take_register(source, span)?;
                let value = self
                    .native_context
                    .storage()
                    .apply_declared(value, &expected)
                    .map_err(|message| BytecodeError::new(message, span))?;
                self.frame_mut().registers[destination] = Some(value);
            }
            Instruction::BuildTuple {
                ref expected,
                destination,
                ref elements,
            } => {
                let values = self.take_registers(elements, span)?;
                self.frame_mut().registers[destination] = Some(
                    self.native_context
                        .storage()
                        .construct_tuple(&expected.substitute(&self.frame().type_bindings), values)
                        .map_err(|message| BytecodeError::new(message, span))?,
                );
            }
            Instruction::BuildArray {
                ref expected,
                destination,
                ref elements,
            } => {
                let values = self.take_registers(elements, span)?;
                self.frame_mut().registers[destination] = Some(
                    self.native_context
                        .storage()
                        .construct_array(&expected.substitute(&self.frame().type_bindings), values)
                        .map_err(|message| BytecodeError::new(message, span))?,
                );
            }
            Instruction::BuildRepeatArray {
                ref expected,
                destination,
                value,
                count,
            } => {
                let value = self.take_register(value, span)?;
                let count = self.take_register(count, span)?;
                let Ok(count) = count.get_cloned::<usize>() else {
                    return Err(BytecodeError::new("array repeat count must be usize", span));
                };
                self.frame_mut().registers[destination] = Some(
                    self.native_context
                        .storage()
                        .construct_repeat_array(
                            &expected.substitute(&self.frame().type_bindings),
                            value,
                            count,
                        )
                        .map_err(|message| BytecodeError::new(message, span))?,
                );
            }
            Instruction::BuildRange {
                destination,
                start,
                end,
            } => {
                let start = self.take_register(start, span)?;
                let end = self.take_register(end, span)?;
                let range = self
                    .native_context
                    .syntax_constructor("range", vec![start, end])
                    .map_err(|message| BytecodeError::new(message, span))?;
                self.frame_mut().registers[destination] = Some(range);
            }
            Instruction::BuildOptionNone {
                destination,
                ref item_type,
            } => {
                let item_type = item_type.substitute(&self.frame().type_bindings);
                let value = self
                    .native_context
                    .none(&item_type)
                    .map_err(|message| BytecodeError::new(message, span))?;
                self.frame_mut().registers[destination] = Some(value);
            }
            Instruction::BuildOptionSome {
                destination,
                source,
                ref item_type,
            } => {
                let item_type = item_type.substitute(&self.frame().type_bindings);
                let value = self.take_register(source, span)?;
                let value = self
                    .native_context
                    .storage()
                    .construct_option(&Type::Option(Box::new(item_type)), Some(value))
                    .map_err(|message| BytecodeError::new(message, span))?;
                self.frame_mut().registers[destination] = Some(value);
            }
            Instruction::BuildResultOk {
                destination,
                source,
                ref result_type,
            } => {
                let result_type = result_type.substitute(&self.frame().type_bindings);
                let value = self.take_register(source, span)?;
                let value = self
                    .native_context
                    .storage()
                    .construct_result(&result_type, Ok(value))
                    .map_err(|message| BytecodeError::new(message, span))?;
                self.frame_mut().registers[destination] = Some(value);
            }
            Instruction::BuildResultErr {
                destination,
                source,
                ref result_type,
            } => {
                let result_type = result_type.substitute(&self.frame().type_bindings);
                let value = self.take_register(source, span)?;
                let value = self
                    .native_context
                    .storage()
                    .construct_result(&result_type, Err(value))
                    .map_err(|message| BytecodeError::new(message, span))?;
                self.frame_mut().registers[destination] = Some(value);
            }
            _ => unreachable!("non-storage instruction"),
        }
        Ok(())
    }
}
