//! A declaration-selected storage representation. Collection algorithms live
//! in the registering library; this contract only exposes ownership and access.
use std::{alloc::Layout, any::TypeId, ptr, rc::Rc};

use super::{
    DropKind, DynamicLayout, DynamicValue, DynamicValueMut, DynamicValueRef, OwnedElements,
    SequenceBorrowLedger,
};

/// A storage declaration's physical representation and indexed access contract.
///
/// # Safety
/// `item` and `item_mut` must resolve an index to the same owned slot, including
/// its layout and initialization state. Its address and identity must remain
/// stable during a borrow. Shared access must not relocate or mutate the payload.
/// A successful projection must have the element layout declared by `build`;
/// mutable projection must not alter the slot or its state while resolving it.
/// A drained cursor must exclusively own the removed slots. Implementations must
/// enforce their lease ledger before operations that invalidate element paths.
pub unsafe trait SequenceBackend: 'static {
    fn build(
        layout: &DynamicLayout,
        elements: &mut dyn Iterator<Item = Result<DynamicValue, String>>,
    ) -> Result<Self, String>
    where
        Self: Sized;
    fn len(&self) -> usize;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn item(&self, index: usize) -> Result<DynamicValueRef<'_>, String>;
    fn item_mut(&mut self, index: usize) -> Result<DynamicValueMut<'_>, String>;
    fn borrows(&self) -> Rc<SequenceBorrowLedger>;
    /// Transfer the backing allocation into a cursor, leaving an empty header.
    fn drain(&mut self) -> Result<OwnedElements, String>;
}

impl DynamicValueRef<'_> {
    /// Inspect the exact header selected by the sequence declaration.
    pub fn with_sequence_backend<B: SequenceBackend, R>(
        &self,
        callback: impl FnOnce(&B) -> Result<R, String>,
    ) -> Result<R, String> {
        let (pointer, layout) = self.root.project(&self.path)?;
        if !matches!(&layout.drop_kind, DropKind::Sequence { backend, .. } if backend.identity == TypeId::of::<B>())
        {
            return Err("sequence backend differs from its declaration".into());
        }
        // SAFETY: project checked the live path, the descriptor identifies B,
        // and the root is shared for the duration of the callback.
        callback(unsafe { &*pointer.cast::<B>() })
    }
}

type BuildSequence = unsafe fn(
    *mut u8,
    &DynamicLayout,
    &mut dyn Iterator<Item = Result<DynamicValue, String>>,
) -> Result<(), String>;

#[derive(Clone, Copy)]
pub(super) struct SequenceOps {
    pub(super) identity: TypeId,
    pub(super) layout: Layout,
    drop_value: unsafe fn(*mut u8),
    build: BuildSequence,
    shared: unsafe fn(*const u8) -> *const dyn SequenceBackend,
    mutable: unsafe fn(*mut u8) -> *mut dyn SequenceBackend,
}

impl SequenceOps {
    pub(super) fn of<B: SequenceBackend>() -> Self {
        Self {
            identity: TypeId::of::<B>(),
            layout: Layout::new::<B>(),
            drop_value: super::drop_rust::<B>,
            build: build::<B>,
            shared: shared::<B>,
            mutable: mutable::<B>,
        }
    }
    pub(super) unsafe fn build(
        &self,
        pointer: *mut u8,
        layout: &DynamicLayout,
        values: &mut dyn Iterator<Item = Result<DynamicValue, String>>,
    ) -> Result<(), String> {
        unsafe { (self.build)(pointer, layout, values) }
    }
    pub(super) unsafe fn drop_value(&self, pointer: *mut u8) {
        unsafe { (self.drop_value)(pointer) }
    }
    /// The caller retains the initialized header for the returned lifetime.
    pub(super) unsafe fn shared<'a>(&self, pointer: *const u8) -> &'a dyn SequenceBackend {
        unsafe { &*(self.shared)(pointer) }
    }
    /// The caller exclusively borrows the initialized header for the returned lifetime.
    pub(super) unsafe fn mutable<'a>(&self, pointer: *mut u8) -> &'a mut dyn SequenceBackend {
        unsafe { &mut *(self.mutable)(pointer) }
    }
}

unsafe fn build<B: SequenceBackend>(
    pointer: *mut u8,
    layout: &DynamicLayout,
    values: &mut dyn Iterator<Item = Result<DynamicValue, String>>,
) -> Result<(), String> {
    let value = B::build(layout, values)?;
    // Only a completed header is published; errors and unwind drop the builder.
    unsafe { ptr::write(pointer.cast::<B>(), value) };
    Ok(())
}
unsafe fn shared<B: SequenceBackend>(pointer: *const u8) -> *const dyn SequenceBackend {
    pointer.cast::<B>()
}
unsafe fn mutable<B: SequenceBackend>(pointer: *mut u8) -> *mut dyn SequenceBackend {
    pointer.cast::<B>()
}
