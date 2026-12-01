//! Copy native bytes and managed identity handles according to their layouts.

use std::{ptr, rc::Rc};

use super::{DropKind, DynamicLayout, DynamicPathStep, DynamicValue, InitState};

pub(super) unsafe fn copy_handle<T: Clone>(source: *const u8, destination: *mut u8) {
    // SAFETY: registration binds both aligned addresses to exactly T. Clone
    // completes before writing, so a panic leaves the destination uninitialized.
    let value = unsafe { &*source.cast::<T>() }.clone();
    unsafe { ptr::write(destination.cast::<T>(), value) };
}

impl DynamicValue {
    /// The caller retains an initialized source matching this exact descriptor.
    pub(super) unsafe fn copy_at(
        descriptor: Rc<DynamicLayout>,
        source: *const u8,
        state: &InitState,
    ) -> Result<Self, String> {
        if !state.is_live() {
            return Err("native value has been moved".into());
        }
        if !descriptor.is_copy() {
            return Err(format!("{} is not Copy", descriptor.rils_type()));
        }
        // None owns no active child; copying it only needs to initialize its tag.
        if matches!(descriptor.drop_kind, DropKind::Option { .. })
            && unsafe { ptr::read(source) } == 0
        {
            return Self::none(descriptor);
        }
        if descriptor.bitwise_copy {
            let mut result = Self::uninitialized(descriptor.clone());
            // SAFETY: this guarantee is propagated only from Rust Copy leaves.
            // The initialized source and destination have disjoint storage.
            unsafe {
                ptr::copy_nonoverlapping(
                    source,
                    result.storage.pointer_mut(),
                    descriptor.layout.size(),
                );
            }
            result.state = state.clone();
            return Ok(result);
        }
        match &descriptor.drop_kind {
            DropKind::Rust { copy_handle, .. } => {
                let mut result = Self::uninitialized(descriptor.clone());
                if let Some(copy) = copy_handle {
                    // SAFETY: both allocations match the registered Rust type.
                    unsafe { copy(source, result.storage.pointer_mut()) };
                } else {
                    // SAFETY: copy_of requires Rust Copy; these bytes own no
                    // managed resources and the allocations are disjoint.
                    unsafe {
                        ptr::copy_nonoverlapping(
                            source,
                            result.storage.pointer_mut(),
                            descriptor.layout.size(),
                        )
                    };
                }
                result.state = state.clone();
                Ok(result)
            }
            DropKind::Option { item, item_offset } => {
                // SAFETY: an initialized option always has its tag byte;
                // inactive payload bytes are not interpreted as a child.
                if unsafe { ptr::read(source) } == 0 {
                    return Self::none(descriptor.clone());
                }
                // SAFETY: Some owns a live aligned child at the layout's offset.
                let child = unsafe {
                    Self::copy_at(
                        item.clone(),
                        source.add(*item_offset),
                        state.child(DynamicPathStep::Some),
                    )
                }?;
                Self::some(descriptor.clone(), child)
            }
            DropKind::Variant(variant) => {
                // SAFETY: a constructed variant owns its active child's bytes.
                let index = unsafe { ptr::read(source.cast::<u32>()) } as usize;
                let child = unsafe {
                    Self::copy_at(
                        variant.alternatives[index].clone(),
                        source.add(variant.payload_offset),
                        state.child(DynamicPathStep::Variant(index)),
                    )
                }?;
                Self::variant(descriptor.clone(), index, child)
            }
            DropKind::Record(_) | DropKind::Array { .. } => {
                let mut result = Self::uninitialized(descriptor.clone());
                result.state = InitState::Full;
                for index in 0..descriptor.field_count().expect("inline aggregate") {
                    result
                        .state
                        .replace(&[DynamicPathStep::Field(index)], InitState::Empty);
                }
                for index in 0..descriptor.field_count().expect("inline aggregate") {
                    let (offset, layout) = descriptor.field_slot(index)?;
                    let step = DynamicPathStep::Field(index);
                    if !state.child(step).is_live() {
                        continue;
                    }
                    let mut child =
                        unsafe { Self::copy_at(layout, source.add(offset), state.child(step)) }?;
                    unsafe {
                        ptr::copy_nonoverlapping(
                            child.storage.pointer(),
                            result.storage.pointer_mut().add(offset),
                            child.storage.size(),
                        );
                    }
                    result
                        .state
                        .replace(&[step], std::mem::take(&mut child.state));
                }
                Ok(result)
            }
            DropKind::Sequence { .. } => unreachable!("owned sequences are not Copy"),
        }
    }
}
