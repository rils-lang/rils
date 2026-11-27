//! Runtime-composed layouts for generic native payloads.

use std::{
    alloc::Layout,
    any::TypeId,
    cell::OnceCell,
    ops::Deref,
    ptr,
    rc::{Rc, Weak},
};

use rils_syntax::Type;

use crate::storage::RawStorage;

mod array;
mod buffer;
pub use buffer::ValueBuffer;
mod compatibility;
mod copy;
mod domain;
pub use domain::{DeferredLayout, LayoutContext, LayoutDomain, LayoutSource};
mod edit;
mod mutable;
mod object;
pub use mutable::DynamicValueMut;
mod operations;
mod owned_elements;
mod path;
mod path_borrows;
mod projection_path;
mod record;
mod sequence;
mod sequence_backend;
mod sequence_borrows;
pub use sequence_backend::SequenceBackend;
mod slot;
pub use owned_elements::OwnedElements;
mod indexed;
pub use indexed::IndexedView;
mod drop;
mod state;
mod sum;
use state::InitState;
mod variant;
mod visit;
pub use object::{CompactDynamicObject, DynamicObject};
pub use operations::{DynamicCallContext, DynamicType};
pub use path::{DynamicPathStep, DynamicValueRef};
pub use path_borrows::DynamicPathLease;
pub use record::{DynamicField, FieldLookup, LayoutBindings};
pub use sequence_borrows::{SequenceBorrowLedger, SequenceItemLease, SequenceIteratorLease};
pub use slot::{DynamicProjection, DynamicSlot};

use record::RecordLayout;
use variant::VariantLayout;

#[derive(Clone)]
enum DropKind {
    Rust {
        type_id: TypeId,
        drop_value: unsafe fn(*mut u8),
        copy_handle: Option<unsafe fn(*const u8, *mut u8)>,
    },
    Option {
        item: Rc<DynamicLayout>,
        item_offset: usize,
    },
    Record(Rc<RecordLayout>),
    Array {
        item: Rc<DynamicLayout>,
        length: usize,
        stride: usize,
    },
    Variant(Rc<VariantLayout>),
    Sequence {
        item: domain::LayoutLink,
        backend: sequence_backend::SequenceOps,
    },
}

/// A concrete Rust layout or a composite layout assembled from runtime types.
/// Optional values use an explicit byte tag followed by an aligned payload;
/// this is Rils' layout and does not assume Rust's `Option<T>` ABI.
pub struct DynamicLayout {
    node: Rc<LayoutNode>,
    domain: Weak<LayoutDomain>,
    owner: Option<Rc<LayoutDomain>>,
    index: usize,
}

/// Immutable node data. Owned handles, rather than graph edges, retain the domain.
#[doc(hidden)]
#[derive(Clone)]
pub struct LayoutNode {
    rils_type: Type,
    layout: Layout,
    copy: bool,
    bitwise_copy: bool,
    drop_kind: DropKind,
}

impl Deref for DynamicLayout {
    type Target = LayoutNode;
    fn deref(&self) -> &LayoutNode {
        &self.node
    }
}

impl DynamicLayout {
    pub fn of<T: 'static>(rils_type: Type) -> Rc<Self> {
        Self::from_node(LayoutNode {
            rils_type,
            layout: Layout::new::<T>(),
            copy: false,
            bitwise_copy: false,
            drop_kind: DropKind::Rust {
                type_id: TypeId::of::<T>(),
                drop_value: drop_rust::<T>,
                copy_handle: None,
            },
        })
    }

    pub fn copy_of<T: Copy + 'static>(rils_type: Type) -> Rc<Self> {
        let layout = Self::of::<T>(rils_type);
        let mut node = (*layout.node).clone();
        node.copy = true;
        node.bitwise_copy = true;
        Self::from_node(node)
    }

    /// Register a Rils Copy identity handle whose Rust representation needs
    /// `Clone` to retain its owner. Copying this layout never duplicates the
    /// managed pointer's bytes without retaining its reference count.
    pub fn copy_handle_of<T: Clone + 'static>(rils_type: Type) -> Rc<Self> {
        let layout = Self::of::<T>(rils_type);
        let mut node = (*layout.node).clone();
        node.copy = true;
        let DropKind::Rust { copy_handle, .. } = &mut node.drop_kind else {
            unreachable!()
        };
        *copy_handle = Some(copy::copy_handle::<T>);
        Self::from_node(node)
    }

    pub fn option(item: Rc<Self>) -> Result<Rc<Self>, String> {
        let (layout, item_offset) = Layout::new::<u8>()
            .extend(item.layout)
            .map_err(|_| "optional native layout exceeds the address space".to_owned())?;
        Ok(Self::from_node(LayoutNode {
            rils_type: Type::Option(Box::new(item.rils_type.clone())),
            layout: layout.pad_to_align(),
            copy: item.copy,
            bitwise_copy: item.bitwise_copy,
            drop_kind: DropKind::Option { item, item_offset },
        }))
    }

    pub fn rils_type(&self) -> &Type {
        &self.rils_type
    }

    pub fn layout(&self) -> Layout {
        self.layout
    }

    /// Whether inline storage contains a sequence header. This does not resolve
    /// any deferred element layouts.
    pub fn has_sequence_children(&self) -> bool {
        match &self.drop_kind {
            DropKind::Sequence { .. } => true,
            DropKind::Array { item, .. } | DropKind::Option { item, .. } => {
                item.has_sequence_children()
            }
            DropKind::Record(record) => record
                .fields
                .iter()
                .any(|field| field.layout.has_sequence_children()),
            DropKind::Variant(variant) => variant
                .alternatives
                .iter()
                .any(|child| child.has_sequence_children()),
            DropKind::Rust { .. } => false,
        }
    }

    pub fn is_copy(&self) -> bool {
        self.copy
    }

    /// Whether this layout stores one concrete Rust value rather than a
    /// runtime-composed option, record, variant, or sequence.
    pub fn is_rust_value(&self) -> bool {
        matches!(self.drop_kind, DropKind::Rust { .. })
    }

    /// Check a registered leaf representation without accessing its bytes.
    pub fn is_rust_type<T: 'static>(&self) -> bool {
        matches!(self.drop_kind, DropKind::Rust { type_id, .. } if type_id == TypeId::of::<T>())
    }

    pub fn option_item(&self) -> Option<Rc<Self>> {
        match &self.drop_kind {
            DropKind::Option { item, .. } => Some(item.retained()),
            _ => None,
        }
    }
}

/// One owned value in a runtime-composed layout. Moving a child into an option
/// transfers its initialization state, so every Rust destructor runs once.
pub struct DynamicValue {
    descriptor: Rc<DynamicLayout>,
    storage: RawStorage,
    state: InitState,
    path_borrows: OnceCell<Rc<path_borrows::PathBorrowLedger>>,
}

impl DynamicValue {
    pub fn from_rust<T: 'static>(descriptor: Rc<DynamicLayout>, value: T) -> Result<Self, String> {
        if !matches!(
            descriptor.drop_kind,
            DropKind::Rust { type_id, .. } if type_id == TypeId::of::<T>()
        ) {
            return Err(format!(
                "native value does not match {}",
                descriptor.rils_type
            ));
        }
        let mut result = Self::uninitialized(descriptor);
        // SAFETY: the descriptor was checked against T and storage has T's layout.
        unsafe { ptr::write(result.storage.pointer_mut().cast::<T>(), value) };
        result.state = InitState::Full;
        Ok(result)
    }

    pub fn none(descriptor: Rc<DynamicLayout>) -> Result<Self, String> {
        let descriptor = DynamicLayout::retain_handle(descriptor);
        if !matches!(descriptor.drop_kind, DropKind::Option { .. }) {
            return Err("None requires an optional layout".into());
        }
        let mut result = Self::uninitialized(descriptor);
        // SAFETY: the first byte of every optional layout is its tag.
        unsafe { ptr::write(result.storage.pointer_mut(), 0) };
        result.state = InitState::Full;
        Ok(result)
    }

    pub fn some(descriptor: Rc<DynamicLayout>, mut item: Self) -> Result<Self, String> {
        item.ensure_initialized()?;
        if item.has_active_references()? {
            return Err("cannot transfer a referenced optional payload".into());
        }
        let DropKind::Option {
            item: expected,
            item_offset,
        } = &descriptor.drop_kind
        else {
            return Err("Some requires an optional layout".into());
        };
        if !expected.compatible_with(&item.descriptor) {
            return Err("optional item layout does not match its descriptor".into());
        }
        let mut result = Self::uninitialized(descriptor.clone());
        // SAFETY: the child has the exact descriptor used by Layout::extend.
        // Copying these bytes transfers ownership; clear the source's live bit
        // before its RawStorage is released.
        unsafe {
            ptr::copy_nonoverlapping(
                item.storage.pointer(),
                result.storage.pointer_mut().add(*item_offset),
                item.storage.size(),
            );
            ptr::write(result.storage.pointer_mut(), 1);
        }
        let state = std::mem::take(&mut item.state);
        result.state = InitState::Full;
        result.state.replace(&[DynamicPathStep::Some], state);
        Ok(result)
    }

    pub fn is_some(&self) -> Result<bool, String> {
        self.ensure_initialized()?;
        if !matches!(self.descriptor.drop_kind, DropKind::Option { .. }) {
            return Err("value is not optional".into());
        }
        // SAFETY: optional values are initialized with tag 0 or 1.
        Ok(unsafe { ptr::read(self.storage.pointer()) == 1 })
    }

    /// Borrow the live item of an optional layout after checking its Rust type.
    pub fn with_option<T: 'static, R>(&self, f: impl FnOnce(Option<&T>) -> R) -> Result<R, String> {
        let DropKind::Option { item, item_offset } = &self.descriptor.drop_kind else {
            return Err("value is not optional".into());
        };
        if !matches!(item.drop_kind, DropKind::Rust { type_id, .. } if type_id == TypeId::of::<T>())
        {
            return Err(format!(
                "optional item is not {}",
                std::any::type_name::<T>()
            ));
        }
        if !self.is_some()? {
            return Ok(f(None));
        }
        // SAFETY: the option tag is 1, the child layout was checked against T,
        // and Layout::extend established the aligned child offset.
        Ok(f(Some(unsafe {
            &*self.storage.pointer().add(*item_offset).cast::<T>()
        })))
    }

    pub fn take_option(mut self) -> Result<Option<Self>, String> {
        let DropKind::Option { item, item_offset } = &self.descriptor.drop_kind else {
            return Err("value is not optional".into());
        };
        if !self.is_some()? {
            return Ok(None);
        }
        let mut child = Self::uninitialized(item.clone());
        // SAFETY: tag 1 guarantees an initialized child at the aligned offset.
        // Set tag 0 after transferring bytes to avoid a second drop.
        unsafe {
            ptr::copy_nonoverlapping(
                self.storage.pointer().add(*item_offset),
                child.storage.pointer_mut(),
                item.layout.size(),
            );
            ptr::write(self.storage.pointer_mut(), 0);
        }
        child.state = self.state.take_child(DynamicPathStep::Some);
        Ok(Some(child))
    }

    pub fn with<T: 'static, R>(&self, f: impl FnOnce(&T) -> R) -> Result<R, String> {
        if !matches!(
            self.descriptor.drop_kind,
            DropKind::Rust { type_id, .. } if type_id == TypeId::of::<T>()
        ) {
            return Err(format!(
                "native value is not {}",
                std::any::type_name::<T>()
            ));
        }
        self.ensure_initialized()?;
        // SAFETY: descriptor identity was checked and the value is initialized.
        Ok(unsafe { f(&*self.storage.pointer().cast::<T>()) })
    }

    pub fn with_mut<T: 'static, R>(&mut self, f: impl FnOnce(&mut T) -> R) -> Result<R, String> {
        if !matches!(
            self.descriptor.drop_kind,
            DropKind::Rust { type_id, .. } if type_id == TypeId::of::<T>()
        ) {
            return Err(format!(
                "native value is not {}",
                std::any::type_name::<T>()
            ));
        }
        self.ensure_initialized()?;
        // SAFETY: descriptor identity was checked and &mut self gives
        // exclusive access to the initialized Rust value.
        Ok(unsafe { f(&mut *self.storage.pointer_mut().cast::<T>()) })
    }

    /// Consume one concrete Rust leaf without cloning its payload.
    #[allow(
        clippy::result_large_err,
        reason = "failed conversion returns the original owner without allocating"
    )]
    pub fn into_rust<T: 'static>(mut self) -> Result<T, (Self, String)> {
        if !matches!(
            self.descriptor.drop_kind,
            DropKind::Rust { type_id, .. } if type_id == TypeId::of::<T>()
        ) {
            return Err((
                self,
                format!("native value is not {}", std::any::type_name::<T>()),
            ));
        }
        if let Err(error) = self.ensure_initialized() {
            return Err((self, error));
        }
        // SAFETY: the descriptor checked T and this value owns the initialized
        // payload. Clearing the live bit transfers its sole destructor to T.
        let value = unsafe { ptr::read(self.storage.pointer().cast::<T>()) };
        self.state = InitState::Empty;
        Ok(value)
    }

    pub fn copy_owned(&self) -> Result<Self, String> {
        self.ensure_initialized()?;
        // SAFETY: this owner retains the initialized source for the whole copy.
        unsafe { Self::copy_at(self.descriptor.clone(), self.storage.pointer(), &self.state) }
    }

    pub fn descriptor(&self) -> &DynamicLayout {
        &self.descriptor
    }

    pub fn layout_handle(&self) -> Rc<DynamicLayout> {
        self.descriptor.clone()
    }

    pub fn is_inline(&self) -> bool {
        self.storage.is_inline()
    }

    pub(crate) fn has_layout(&self, layout: &Rc<DynamicLayout>) -> bool {
        self.descriptor.compatible_with(layout)
    }

    fn uninitialized(descriptor: Rc<DynamicLayout>) -> Self {
        let descriptor = DynamicLayout::retain_handle(descriptor);
        Self {
            storage: RawStorage::new(descriptor.layout, descriptor.copy),
            descriptor,
            state: InitState::Empty,
            path_borrows: OnceCell::new(),
        }
    }

    fn ensure_initialized(&self) -> Result<(), String> {
        if self.state.is_live() {
            Ok(())
        } else {
            Err("native value has been moved".into())
        }
    }
}

impl Drop for DynamicValue {
    fn drop(&mut self) {
        if self.state.is_live() {
            // SAFETY: initialized is set only after writing this exact layout.
            unsafe {
                self.descriptor
                    .drop_value(self.storage.pointer_mut(), std::mem::take(&mut self.state))
            };
        }
    }
}

unsafe fn drop_rust<T>(pointer: *mut u8) {
    // SAFETY: the caller guarantees one initialized T at this address.
    unsafe { ptr::drop_in_place(pointer.cast::<T>()) };
}
