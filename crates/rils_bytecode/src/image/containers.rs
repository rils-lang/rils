//! Raw linear-layout VM containers (`Vec`, `VecDeque`, `BinaryHeap`, `HashMap`, `HashSet`,
//! `BTreeMap`, `BTreeSet`), zero-boxing cursors (`VmCursor`), and borrow leases.

use std::{
    cell::{Cell, UnsafeCell},
    rc::Rc,
};

use rils_execution::value::Value;
use rils_native::LayoutId;

use crate::image::{LayoutTable, borrow::BorrowHeader};

pub(in crate::image) mod cursor_impls;
pub(in crate::image) mod hash_table;
pub(in crate::image) mod key_ops;
mod lazy_cursor;
pub(in crate::image) mod ordered_buf;
pub(in crate::image) mod raw_buf;

pub(in crate::image) use lazy_cursor::{
    VmIntoIterPlan, VmLazyAdapter, VmLazyKind, VmLazySource, lazy_adapter_to_value,
    resolve_into_iter_plan, resolve_lazy_source_layout,
};

use hash_table::RawHashTable;
use ordered_buf::RawOrderedTable;
use raw_buf::{RawBuf, RawDequeBuf};

/// Structural kind of a raw linear-layout VM collection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VmCollectionKind {
    Vec,
    VecDeque,
    BinaryHeap,
    HashMap,
    HashSet,
    BTreeMap,
    BTreeSet,
}

impl VmCollectionKind {
    pub(in crate::image) fn from_type_name(name: &str, arg_count: usize) -> Option<Self> {
        match (name, arg_count) {
            ("Vec", 1) => Some(Self::Vec),
            ("VecDeque", 1) => Some(Self::VecDeque),
            ("BinaryHeap", 1) => Some(Self::BinaryHeap),
            ("HashSet", 1) => Some(Self::HashSet),
            ("BTreeSet", 1) => Some(Self::BTreeSet),
            ("HashMap", 2) => Some(Self::HashMap),
            ("BTreeMap", 2) => Some(Self::BTreeMap),
            _ => None,
        }
    }
}

/// Backing storage owned inside [`RawCollectionCell`].
pub(in crate::image) enum RawCollectionData {
    Vec(RawBuf),
    Deque(RawDequeBuf),
    Heap(RawBuf),
    HashMap(RawHashTable),
    HashSet(RawHashTable),
    BTreeMap(RawOrderedTable),
    BTreeSet(RawOrderedTable),
}

impl RawCollectionData {
    pub(in crate::image) fn new_empty(
        kind: VmCollectionKind,
        entry_layout: LayoutId,
        layouts: &LayoutTable,
    ) -> Self {
        match kind {
            VmCollectionKind::Vec => Self::Vec(RawBuf::new(entry_layout, layouts)),
            VmCollectionKind::VecDeque => Self::Deque(RawDequeBuf::new(entry_layout, layouts)),
            VmCollectionKind::BinaryHeap => Self::Heap(RawBuf::new(entry_layout, layouts)),
            VmCollectionKind::HashMap => Self::HashMap(RawHashTable::new(entry_layout, layouts)),
            VmCollectionKind::HashSet => Self::HashSet(RawHashTable::new(entry_layout, layouts)),
            VmCollectionKind::BTreeMap => Self::BTreeMap(RawOrderedTable::new(entry_layout)),
            VmCollectionKind::BTreeSet => Self::BTreeSet(RawOrderedTable::new(entry_layout)),
        }
    }

    #[inline]
    pub(in crate::image) fn len(&self) -> usize {
        match self {
            Self::Vec(b) | Self::Heap(b) => b.len(),
            Self::Deque(d) => d.len(),
            Self::HashMap(t) | Self::HashSet(t) => t.len(),
            Self::BTreeMap(o) | Self::BTreeSet(o) => o.len(),
        }
    }

    #[inline]
    pub(in crate::image) fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[inline]
    pub(in crate::image) fn entry_layout(&self) -> LayoutId {
        match self {
            Self::Vec(b) | Self::Heap(b) => b.elem_layout,
            Self::Deque(d) => d.elem_layout,
            Self::HashMap(t) | Self::HashSet(t) => t.entries.elem_layout,
            Self::BTreeMap(o) | Self::BTreeSet(o) => o.entry_layout,
        }
    }

    /// Visits raw pointers to every currently live entry in logical order.
    pub(in crate::image) unsafe fn for_each_entry_ptr<E>(
        &self,
        mut f: impl FnMut(*mut u8) -> Result<(), E>,
    ) -> Result<(), E> {
        match self {
            Self::Vec(b) | Self::Heap(b) => {
                for i in 0..b.len() {
                    f(unsafe { b.elem_ptr(i) })?;
                }
            }
            Self::Deque(d) => {
                for i in 0..d.len() {
                    f(unsafe { d.elem_ptr(i) })?;
                }
            }
            Self::HashMap(t) | Self::HashSet(t) => {
                for i in 0..t.entries.len() {
                    f(unsafe { t.entries.elem_ptr(i) })?;
                }
            }
            Self::BTreeMap(o) | Self::BTreeSet(o) => {
                for chunk in &o.chunks {
                    for i in 0..chunk.len() {
                        f(unsafe { chunk.elem_ptr(i) })?;
                    }
                }
            }
        }
        Ok(())
    }
}

/// Lease classification for a [`ContainerBorrowLease`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::image) enum BorrowLeaseKind {
    /// Element or slice reference borrow (`&v[i]`, `&mut v[i]`, `&[T]`, `&mut [T]`).
    Element,
    /// Shared iterator borrow (`iter()`): blocks structural mutation AND element writes.
    SharedIterator,
    /// Mutable iterator borrow (`iter_mut()`): blocks structural mutation and conflicting
    /// iterators, while permitting element writes through yielded `&mut` references.
    MutIterator,
}

/// Heap cell storing a raw VM collection and its active element/iterator borrow counters.
pub(in crate::image) struct RawCollectionCell {
    active_elem_borrows: Cell<u32>,
    active_iter_borrows: Cell<u32>,
    active_mut_iter_borrows: Cell<u32>,
    pub(in crate::image) data: UnsafeCell<RawCollectionData>,
    pub(in crate::image) layouts: Rc<LayoutTable>,
}

impl RawCollectionCell {
    pub(in crate::image) fn new(data: RawCollectionData, layouts: Rc<LayoutTable>) -> Rc<Self> {
        Rc::new(Self {
            active_elem_borrows: Cell::new(0),
            active_iter_borrows: Cell::new(0),
            active_mut_iter_borrows: Cell::new(0),
            data: UnsafeCell::new(data),
            layouts,
        })
    }

    #[inline]
    pub(in crate::image) fn has_active_borrows(&self) -> bool {
        self.active_elem_borrows.get() > 0
            || self.active_iter_borrows.get() > 0
            || self.active_mut_iter_borrows.get() > 0
    }

    #[inline]
    pub(in crate::image) fn check_structural_mutation(&self) -> Result<(), &'static str> {
        if self.has_active_borrows() {
            Err("cannot structurally mutate a sequence while an element is referenced")
        } else {
            Ok(())
        }
    }

    #[inline]
    pub(in crate::image) fn check_element_write(&self) -> Result<(), &'static str> {
        if self.active_iter_borrows.get() > 0 {
            Err("cannot mutate a sequence element while it is borrowed by an iterator")
        } else {
            Ok(())
        }
    }

    #[inline]
    pub(in crate::image) fn inc_elem_borrow(&self) -> Result<(), &'static str> {
        let next = self
            .active_elem_borrows
            .get()
            .checked_add(1)
            .ok_or("too many active element references")?;
        self.active_elem_borrows.set(next);
        Ok(())
    }

    #[inline]
    pub(in crate::image) fn dec_elem_borrow(&self) {
        self.active_elem_borrows
            .set(self.active_elem_borrows.get().saturating_sub(1));
    }

    #[inline]
    pub(in crate::image) fn inc_iter_borrow(&self) -> Result<(), &'static str> {
        if self.active_mut_iter_borrows.get() > 0 {
            return Err(
                "cannot immutably iterate a sequence while it is mutably borrowed by an iterator",
            );
        }
        let next = self
            .active_iter_borrows
            .get()
            .checked_add(1)
            .ok_or("too many active iterator references")?;
        self.active_iter_borrows.set(next);
        Ok(())
    }

    #[inline]
    pub(in crate::image) fn dec_iter_borrow(&self) {
        self.active_iter_borrows
            .set(self.active_iter_borrows.get().saturating_sub(1));
    }

    #[inline]
    pub(in crate::image) fn inc_mut_iter_borrow(&self) -> Result<(), &'static str> {
        if self.has_active_borrows() {
            return Err("cannot mutably iterate a sequence while it is already borrowed");
        }
        let next = self
            .active_mut_iter_borrows
            .get()
            .checked_add(1)
            .ok_or("too many active iterator references")?;
        self.active_mut_iter_borrows.set(next);
        Ok(())
    }

    #[inline]
    pub(in crate::image) fn dec_mut_iter_borrow(&self) {
        self.active_mut_iter_borrows
            .set(self.active_mut_iter_borrows.get().saturating_sub(1));
    }
}

impl Drop for RawCollectionCell {
    fn drop(&mut self) {
        let data = self.data.get_mut();
        match data {
            RawCollectionData::Vec(b) | RawCollectionData::Heap(b) => unsafe {
                b.drop_all(&self.layouts)
            },
            RawCollectionData::Deque(d) => unsafe { d.drop_all(&self.layouts) },
            RawCollectionData::HashMap(t) | RawCollectionData::HashSet(t) => {
                t.drop_all(&self.layouts)
            }
            RawCollectionData::BTreeMap(o) | RawCollectionData::BTreeSet(o) => {
                o.drop_all(&self.layouts)
            }
        }
    }
}

/// 8-byte inline frame representation of any raw linear-layout VM collection.
#[repr(transparent)]
pub(in crate::image) struct VmCollection(pub(in crate::image) Rc<RawCollectionCell>);

const _: () = assert!(std::mem::size_of::<VmCollection>() == std::mem::size_of::<usize>());

impl VmCollection {
    #[inline]
    pub(in crate::image) fn new_empty(
        kind: VmCollectionKind,
        entry_layout: LayoutId,
        layouts: Rc<LayoutTable>,
    ) -> Self {
        let data = RawCollectionData::new_empty(kind, entry_layout, &layouts);
        Self(RawCollectionCell::new(data, layouts))
    }

    #[inline]
    pub(in crate::image) fn cell(&self) -> &Rc<RawCollectionCell> {
        &self.0
    }
}

/// Shared borrow guard held by `VmRefKind::Container` (`0b110`) and borrowing iterators (`v.iter()`,
/// `map.iter()`, `set.iter()`). Keeps `RawCollectionCell` alive, blocks structural mutation while
/// active, and retains the owning variable's lexical `root_depth` and `root_header` child borrow.
#[repr(align(8))]
pub(in crate::image) struct ContainerBorrowLease {
    pub(in crate::image) cell: Option<Rc<RawCollectionCell>>,
    pub(in crate::image) kind: BorrowLeaseKind,
    pub(in crate::image) root_depth: u16,
    pub(in crate::image) root_header: Option<*const BorrowHeader>,
    /// Optional parent lease when indexing through nested containers (`&v[i][j]`),
    /// kept alive by `Drop` to hold the outer container borrow open.
    #[allow(dead_code)]
    pub(in crate::image) parent: Option<Rc<ContainerBorrowLease>>,
}

impl ContainerBorrowLease {
    #[inline]
    pub(in crate::image) fn cell(&self) -> &Rc<RawCollectionCell> {
        self.cell
            .as_ref()
            .expect("collection borrow lease is backed by a RawCollectionCell")
    }

    /// Creates a read-only lease holding a `BorrowHeader::child_count` borrow on a stack slot
    /// (used for zero-copy `&[u8]` byte slices derived from a stack-backed `VmString`).
    ///
    /// # Safety
    /// `header` must remain live for the entire lifetime of this lease.
    pub(in crate::image) unsafe fn new_stack_child(
        header: *const BorrowHeader,
    ) -> Result<Rc<Self>, &'static str> {
        unsafe { BorrowHeader::inc_child(header)? };
        Ok(Rc::new(Self {
            cell: None,
            kind: BorrowLeaseKind::Element,
            root_depth: unsafe { (*header).frame_depth() },
            root_header: Some(header),
            parent: None,
        }))
    }
    /// Creates a new lease, bumping the collection's borrow count and optional `root_header`.
    ///
    /// # Safety
    /// If `root_header` is `Some(h)`, `h` must remain live for the entire lifetime of this lease.
    pub(in crate::image) unsafe fn new(
        cell: Rc<RawCollectionCell>,
        is_iterator: bool,
        root_depth: u16,
        root_header: Option<*const BorrowHeader>,
    ) -> Result<Rc<Self>, &'static str> {
        let kind = if is_iterator {
            BorrowLeaseKind::SharedIterator
        } else {
            BorrowLeaseKind::Element
        };
        unsafe { Self::new_with_kind(cell, kind, root_depth, root_header, None) }
    }

    /// Creates a new lease optionally chaining a parent container lease (`&v[i][j]`).
    ///
    /// # Safety
    /// If `root_header` is `Some(h)`, `h` must remain live for the entire lifetime of this lease.
    pub(in crate::image) unsafe fn new_nested(
        cell: Rc<RawCollectionCell>,
        is_iterator: bool,
        root_depth: u16,
        root_header: Option<*const BorrowHeader>,
        parent: Option<Rc<ContainerBorrowLease>>,
    ) -> Result<Rc<Self>, &'static str> {
        let kind = if is_iterator {
            BorrowLeaseKind::SharedIterator
        } else {
            BorrowLeaseKind::Element
        };
        unsafe { Self::new_with_kind(cell, kind, root_depth, root_header, parent) }
    }

    /// Creates a new lease with an explicit [`BorrowLeaseKind`].
    ///
    /// # Safety
    /// If `root_header` is `Some(h)`, `h` must remain live for the entire lifetime of this lease.
    pub(in crate::image) unsafe fn new_with_kind(
        cell: Rc<RawCollectionCell>,
        kind: BorrowLeaseKind,
        root_depth: u16,
        root_header: Option<*const BorrowHeader>,
        parent: Option<Rc<ContainerBorrowLease>>,
    ) -> Result<Rc<Self>, &'static str> {
        if let Some(h) = root_header {
            unsafe { BorrowHeader::inc_child(h)? };
        }
        let res = match kind {
            BorrowLeaseKind::Element => cell.inc_elem_borrow(),
            BorrowLeaseKind::SharedIterator => cell.inc_iter_borrow(),
            BorrowLeaseKind::MutIterator => cell.inc_mut_iter_borrow(),
        };
        if let Err(err) = res {
            if let Some(h) = root_header {
                unsafe { BorrowHeader::dec_child(h) };
            }
            return Err(err);
        }
        Ok(Rc::new(Self {
            cell: Some(cell),
            kind,
            root_depth,
            root_header,
            parent,
        }))
    }
}

impl Drop for ContainerBorrowLease {
    fn drop(&mut self) {
        if let Some(cell) = &self.cell {
            match self.kind {
                BorrowLeaseKind::Element => cell.dec_elem_borrow(),
                BorrowLeaseKind::SharedIterator => cell.dec_iter_borrow(),
                BorrowLeaseKind::MutIterator => cell.dec_mut_iter_borrow(),
            }
        }
        if let Some(h) = self.root_header {
            unsafe { BorrowHeader::dec_child(h) };
        }
    }
}

/// Zero-boxing iterator cursor stored inline inside VM frames (no `Box` heap allocation).
#[repr(transparent)]
pub(in crate::image) struct VmCursor(pub(in crate::image) VmCursorState);

const _: () = assert!(std::mem::size_of::<VmCursor>() <= 64);

pub(in crate::image) const SPLIT_SINGLE_BYTE: u8 = 1 << 0;
pub(in crate::image) const SPLIT_EMPTY: u8 = 1 << 1;
pub(in crate::image) const SPLIT_STARTED: u8 = 1 << 2;
pub(in crate::image) const SPLIT_FINISHED: u8 = 1 << 3;

impl VmCursor {
    #[inline]
    pub(in crate::image) fn new(state: VmCursorState) -> Self {
        Self(state)
    }

    pub(in crate::image) fn is_cursor_type_name(name: &str) -> bool {
        matches!(
            name,
            "Iter"
                | "VecDequeIntoIter"
                | "BinaryHeapIntoIter"
                | "HashMapIntoIter"
                | "HashSetIntoIter"
                | "BTreeMapIntoIter"
                | "BTreeSetIntoIter"
        )
    }
}

pub(in crate::image) enum VmCursorState {
    StrSplit {
        source: crate::image::borrow::VmStrRef,
        pattern: crate::image::VmString,
        offset: usize,
        single_byte: u8,
        flags: u8,
    },
    StrRsplit {
        source: crate::image::borrow::VmStrRef,
        pattern: crate::image::VmString,
        end: usize,
        single_byte: u8,
        flags: u8,
    },
    StrSplitWhitespace {
        source: crate::image::borrow::VmStrRef,
        offset: usize,
    },
    StrCharIndices {
        source: crate::image::borrow::VmStrRef,
        offset: usize,
        idx_offset: u8,
        ch_offset: u8,
    },
    StrMatchIndices {
        source: crate::image::borrow::VmStrRef,
        pattern: crate::image::VmString,
        offset: usize,
        idx_offset: u8,
        str_offset: u8,
        flags: u8,
    },
    StrChars {
        source: crate::image::borrow::VmStrRef,
        offset: usize,
    },
    StrBytes {
        source: crate::image::borrow::VmStrRef,
        offset: usize,
    },
    StrLines {
        source: crate::image::borrow::VmStrRef,
        offset: usize,
    },
    SliceBorrow {
        slice: crate::image::borrow::VmSliceRef,
        stride: usize,
        index: usize,
        mutable: bool,
    },
    SeqBorrow {
        lease: Rc<ContainerBorrowLease>,
        index: usize,
        mutable: bool,
    },
    MapBorrow {
        lease: Rc<ContainerBorrowLease>,
        index: usize,
        key_offset: u32,
        val_offset: u32,
        dst_ref0_offset: u32,
        dst_ref1_offset: u32,
        mutable: bool,
    },
    MapFieldBorrow {
        lease: Rc<ContainerBorrowLease>,
        index: usize,
        field_offset: u32,
        mutable: bool,
    },
    OrderedSetBorrow {
        lease: Rc<ContainerBorrowLease>,
        chunk_idx: usize,
        elem_idx: usize,
    },
    OrderedMapBorrow {
        lease: Rc<ContainerBorrowLease>,
        chunk_idx: usize,
        elem_idx: usize,
        key_offset: u32,
        val_offset: u32,
        dst_ref0_offset: u32,
        dst_ref1_offset: u32,
        mutable: bool,
    },
    OrderedMapFieldBorrow {
        lease: Rc<ContainerBorrowLease>,
        chunk_idx: usize,
        elem_idx: usize,
        field_offset: u32,
        mutable: bool,
    },
    SeqOwned {
        cell: Rc<RawCollectionCell>,
        index: usize,
    },
    DequeOwned {
        cell: Rc<RawCollectionCell>,
    },
    OrderedOwned {
        cell: Rc<RawCollectionCell>,
        chunk_idx: usize,
        elem_idx: usize,
    },
    /// Pull-based lazy iterator adapter (`take`/`skip`/`enumerate`/`map`/`filter`/`filter_map`).
    Lazy(Box<VmLazyAdapter>),
    /// Seamless fallback wrapping any legacy `Value`-based `NativeCursor` or `BytecodeIteratorValue`.
    Dynamic(Box<Value>),
}
