//! Destruction follows ownership state, never bytes in moved fields.
use std::ptr;

use super::{DropKind, DynamicLayout, DynamicPathStep, InitState};

impl DynamicLayout {
    pub(super) unsafe fn drop_value(&self, pointer: *mut u8, mut state: InitState) {
        if !state.is_live() {
            return;
        }
        match &self.drop_kind {
            DropKind::Rust { drop_value, .. } => unsafe { drop_value(pointer) },
            DropKind::Option { item, item_offset } => {
                if unsafe { ptr::read(pointer) } == 1 {
                    unsafe {
                        item.drop_value(
                            pointer.add(*item_offset),
                            state.consume_child(DynamicPathStep::Some),
                        )
                    };
                }
            }
            DropKind::Variant(variant) => {
                let index = unsafe { ptr::read(pointer.cast::<u32>()) } as usize;
                unsafe {
                    variant.alternatives[index].drop_value(
                        pointer.add(variant.payload_offset),
                        state.consume_child(DynamicPathStep::Variant(index)),
                    )
                };
            }
            DropKind::Record(_) | DropKind::Array { .. } => {
                let remaining = state.field_range(self.field_count().expect("inline aggregate"));
                let mut children = RecordDrop {
                    layout: self,
                    pointer,
                    state,
                    remaining,
                };
                // The guard resumes at the next field if a Rust destructor unwinds.
                unsafe { children.run() };
            }
            DropKind::Sequence { backend, .. } => unsafe { backend.drop_value(pointer) },
        }
    }
}

struct RecordDrop<'a> {
    layout: &'a DynamicLayout,
    pointer: *mut u8,
    state: InitState,
    remaining: std::ops::Range<usize>,
}

impl RecordDrop<'_> {
    unsafe fn run(&mut self) {
        while let Some(index) = self.remaining.next_back() {
            let state = self.state.consume_child(DynamicPathStep::Field(index));
            if !state.is_live() {
                continue;
            }
            let (offset, child) = self
                .layout
                .field_slot(index)
                .expect("validated inline field");
            // SAFETY: the owner's layout establishes the aligned field range;
            // state identifies exactly the still-owned descendants.
            unsafe { child.drop_value(self.pointer.add(offset), state) };
        }
    }
}

impl Drop for RecordDrop<'_> {
    fn drop(&mut self) {
        unsafe { self.run() };
    }
}
