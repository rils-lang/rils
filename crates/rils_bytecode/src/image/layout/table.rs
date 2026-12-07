//! Target-platform `LayoutTable` built once per `LinkedBytecode`.

use std::{
    alloc::Layout,
    cell::OnceCell,
    collections::{HashMap, HashSet},
    mem::{align_of, size_of},
    rc::Rc,
};

use rils_native::LayoutId;
use rils_value::DynamicLayout;

use crate::{
    ast::EnumVariant,
    runtime_builtins::NativeOwnedContext,
    types::{FloatType, IntegerType, Type},
    value::{HostObject, Value},
};

use super::super::{
    BytecodeError, BytecodeModule, Instruction, RuntimeType, Span,
    containers::{VmCollection, VmCollectionKind, VmCursor},
};

/// Compact capability bitset for a resolved [`VmLayout`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct LayoutFlags(u8);

impl LayoutFlags {
    pub const COPY: Self = Self(1 << 0);
    pub const BITWISE_COPY: Self = Self(1 << 1);
    pub const NEEDS_DROP: Self = Self(1 << 2);
    pub const CONTAINS_REFS: Self = Self(1 << 3);

    #[inline]
    pub const fn empty() -> Self {
        Self(0)
    }

    #[inline]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    #[inline]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    #[inline]
    pub const fn bits(self) -> u8 {
        self.0
    }
}

/// Metadata describing a single `BorrowHeader` node emitted for a borrowable layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BorrowNodeSpec {
    pub parent_delta: i16,
    /// When `true`, nested projections through this node remain pinned to this header
    /// instead of advancing out of bounds (used for enum payloads and coarse aggregates).
    pub coarse_leaf: bool,
}

/// Physical field offset and resolved layout inside a struct, tuple, or record variant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldLayout {
    pub name: String,
    pub offset: u32,
    pub layout_id: LayoutId,
    pub drop_bit_offset: u16,
    /// Relative `BorrowHeader` offset from the enclosing aggregate node (`0` if collapsed).
    pub borrow_node_offset: u16,
}

/// Physical payload layout of a single enum variant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VariantCaseLayout {
    pub name: String,
    pub payload_layout: LayoutId,
}

/// Structural classification of a resolved [`VmLayout`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VmLayoutKind {
    Unit,
    Bool,
    Integer(IntegerType),
    Float(FloatType),
    Char,
    String,
    Str,
    StrRef,
    SliceRef {
        mutable: bool,
        item: LayoutId,
        stride: u32,
    },
    VmRef {
        mutable: bool,
        inner: LayoutId,
    },
    Callable,
    Tuple {
        fields: Box<[FieldLayout]>,
        /// `true` when bit 0 tracks whole-aggregate liveness in addition to non-Copy field bits.
        has_header_bit: bool,
    },
    Record {
        type_id: usize,
        name: String,
        fields: Box<[FieldLayout]>,
        /// `true` when bit 0 tracks whole-aggregate liveness in addition to non-Copy field bits.
        has_header_bit: bool,
    },
    Array {
        item: LayoutId,
        length: usize,
        stride: u32,
        /// `true` when each element has its own `BorrowHeader` subtree (`1 + idx * item.borrow_nodes`).
        per_elem_borrow: bool,
    },
    Slice {
        item: LayoutId,
    },
    Option {
        item: LayoutId,
        item_offset: u32,
    },
    Result {
        ok: LayoutId,
        err: LayoutId,
        payload_offset: u32,
    },
    Variant {
        type_id: usize,
        name: String,
        payload_offset: u32,
        variants: Box<[VariantCaseLayout]>,
    },
    Sequence {
        item_type: Option<Type>,
    },
    VmCollection {
        kind: VmCollectionKind,
        entry_layout: Option<LayoutId>,
        key_layout: Option<LayoutId>,
        val_layout: Option<LayoutId>,
        item_type: Option<Type>,
    },
    VmCursor {
        item_layout: Option<LayoutId>,
        item_type: Option<Type>,
    },
    RustLeaf,
    Host {
        name: String,
    },
    Opaque,
}

/// Resolved target-platform layout entry owned by a [`LayoutTable`].
#[derive(Clone)]
pub struct VmLayout {
    pub ty: Type,
    pub size: u32,
    pub align: u16,
    pub drop_bits: u16,
    /// Number of `BorrowHeader` nodes needed when a slot of this layout is borrowed (always >= 1).
    pub borrow_nodes: u16,
    pub flags: LayoutFlags,
    pub kind: VmLayoutKind,
    dynamic_layout: OnceCell<Rc<DynamicLayout>>,
}

impl std::fmt::Debug for VmLayout {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VmLayout")
            .field("ty", &self.ty)
            .field("size", &self.size)
            .field("align", &self.align)
            .field("drop_bits", &self.drop_bits)
            .field("borrow_nodes", &self.borrow_nodes)
            .field("flags", &self.flags)
            .field("kind", &self.kind)
            .field("has_dynamic_layout", &self.dynamic_layout.get().is_some())
            .finish()
    }
}

impl VmLayout {
    #[inline]
    pub fn is_copy(&self) -> bool {
        self.flags.contains(LayoutFlags::COPY)
    }

    #[inline]
    pub fn is_bitwise_copy(&self) -> bool {
        self.flags.contains(LayoutFlags::BITWISE_COPY)
    }

    #[inline]
    pub fn needs_drop(&self) -> bool {
        self.flags.contains(LayoutFlags::NEEDS_DROP)
    }

    #[inline]
    pub fn contains_refs(&self) -> bool {
        self.flags.contains(LayoutFlags::CONTAINS_REFS)
    }

    #[inline]
    pub fn dynamic_layout(&self) -> Option<&Rc<DynamicLayout>> {
        self.dynamic_layout.get()
    }

    fn alloc_layout(&self) -> Result<Layout, BytecodeError> {
        Layout::from_size_align(self.size as usize, usize::from(self.align)).map_err(|_| {
            BytecodeError::new("resolved layout exceeds address space", Span::default())
        })
    }
}

/// Immutable per-link table mapping canonical concrete [`Type`]s to [`LayoutId`].
#[derive(Clone, Debug)]
pub struct LayoutTable {
    layouts: Box<[VmLayout]>,
    ids: HashMap<Type, LayoutId>,
    opaque_value_id: LayoutId,
    opaque_cursor_id: LayoutId,
}

impl LayoutTable {
    #[inline]
    pub(in crate::image) fn opaque_value_layout(&self) -> LayoutId {
        self.opaque_value_id
    }

    #[inline]
    pub(in crate::image) fn opaque_cursor_layout(&self) -> LayoutId {
        self.opaque_cursor_id
    }

    pub(in crate::image) fn build(
        module: &BytecodeModule,
        linked_types: &[RuntimeType],
        native_context: &NativeOwnedContext,
    ) -> Result<Self, BytecodeError> {
        let mut builder = LayoutTableBuilder {
            linked_types,
            native_context,
            layouts: Vec::new(),
            ids: HashMap::new(),
            in_progress: HashSet::new(),
            ref_cache: HashMap::new(),
        };

        // Pre-intern common primitive layouts needed by VM instructions and empty tuples/variants.
        builder.intern(&Type::Unit)?;
        builder.intern(&Type::Bool)?;
        builder.intern(&Type::Integer(IntegerType::U32))?;
        builder.intern(&Type::Integer(IntegerType::Usize))?;

        for function in &module.functions {
            for ty in &function.local_types {
                builder.intern(ty)?;
            }
            for ty in &function.register_types {
                builder.intern(ty)?;
            }
            for ty in &function.parameter_types {
                builder.intern(ty)?;
            }
            builder.intern(&function.return_type)?;
            for item in &function.instructions {
                match &item.instruction {
                    Instruction::BuildTuple { expected, .. }
                    | Instruction::BuildArray { expected, .. }
                    | Instruction::BuildRepeatArray { expected, .. } => {
                        builder.intern(expected)?;
                    }
                    Instruction::BuildOptionNone { item_type, .. }
                    | Instruction::BuildOptionSome { item_type, .. } => {
                        builder.intern(&Type::Option(Box::new(item_type.clone())))?;
                    }
                    Instruction::BuildResultOk { result_type, .. }
                    | Instruction::BuildResultErr { result_type, .. } => {
                        builder.intern(result_type)?;
                    }
                    Instruction::Construct {
                        type_id, arguments, ..
                    } => {
                        if let Some(def) = linked_types.get(*type_id) {
                            let name = match def {
                                RuntimeType::Struct(s) => s.name.clone(),
                                RuntimeType::Enum(e) => e.name.clone(),
                            };
                            builder.intern(&Type::Named {
                                name,
                                arguments: arguments.clone(),
                            })?;
                        }
                    }
                    _ => {}
                }
            }
        }
        for import in &module.native_imports {
            if let Some(params) = &import.signature.parameters {
                for ty in params {
                    builder.intern(ty)?;
                }
            }
            builder.intern(&import.signature.return_type)?;
        }
        for slot in &module.data {
            builder.intern(&slot.ty)?;
        }
        // Intern collection & cursor element types in a single bounded pass once container headers
        // are already registered in `builder.ids`, so `Vec<Point>[0].x` and `HashMap<K, V>` always
        // have concrete entry/key/value layouts without diverging on non-regular polymorphic
        // recursion (`struct Node<T> { children: Vec<Node<(T,)>> }`).
        let initial_len = builder.layouts.len();
        for cursor in 0..initial_len {
            let extra_types: Vec<Type> = match &builder.layouts[cursor].kind {
                VmLayoutKind::Sequence { item_type } | VmLayoutKind::VmCursor { item_type, .. } => {
                    item_type.iter().cloned().collect()
                }
                VmLayoutKind::VmCollection {
                    kind, item_type, ..
                } => {
                    let mut list: Vec<Type> = item_type.iter().cloned().collect();
                    if matches!(kind, VmCollectionKind::HashMap | VmCollectionKind::BTreeMap)
                        && let Type::Named { arguments, .. } = &builder.layouts[cursor].ty
                        && arguments.len() == 2
                    {
                        list.push(arguments[0].clone());
                        list.push(arguments[1].clone());
                    }
                    list
                }
                _ => Vec::new(),
            };
            for ty in extra_types {
                if ty.is_concrete_type() {
                    let _ = builder.intern(&ty);
                }
            }
        }
        // Populate resolved `LayoutId`s on all `VmCollection` and `VmCursor` entries.
        for layout in &mut builder.layouts {
            match &mut layout.kind {
                VmLayoutKind::VmCollection {
                    kind,
                    entry_layout,
                    key_layout,
                    val_layout,
                    item_type,
                } => {
                    if let Some(ty) = item_type.as_ref() {
                        *entry_layout = builder.ids.get(ty).copied();
                    }
                    if matches!(kind, VmCollectionKind::HashMap | VmCollectionKind::BTreeMap)
                        && let Type::Named { arguments, .. } = &layout.ty
                        && arguments.len() == 2
                    {
                        *key_layout = builder.ids.get(&arguments[0]).copied();
                        *val_layout = builder.ids.get(&arguments[1]).copied();
                    }
                }
                VmLayoutKind::VmCursor {
                    item_layout,
                    item_type,
                } => {
                    if let Some(ty) = item_type.as_ref() {
                        *item_layout = builder.ids.get(ty).copied();
                    }
                }
                _ => {}
            }
        }

        let opaque_value_id = LayoutId(u32::try_from(builder.layouts.len()).map_err(|_| {
            BytecodeError::new("linked layout table exceeds u32 capacity", Span::default())
        })?);
        builder.layouts.push(VmLayout {
            ty: Type::Unknown,
            size: checked_size(size_of::<Value>())?,
            align: checked_align(align_of::<Value>())?,
            drop_bits: 1,
            borrow_nodes: 1,
            flags: LayoutFlags::NEEDS_DROP.union(LayoutFlags::CONTAINS_REFS),
            kind: VmLayoutKind::Opaque,
            dynamic_layout: OnceCell::new(),
        });

        let opaque_cursor_id = LayoutId(u32::try_from(builder.layouts.len()).map_err(|_| {
            BytecodeError::new("linked layout table exceeds u32 capacity", Span::default())
        })?);
        builder.layouts.push(VmLayout {
            ty: Type::Unknown,
            size: checked_size(size_of::<VmCursor>())?,
            align: checked_align(align_of::<VmCursor>())?,
            drop_bits: 1,
            borrow_nodes: 1,
            flags: LayoutFlags::NEEDS_DROP.union(LayoutFlags::CONTAINS_REFS),
            kind: VmLayoutKind::VmCursor {
                item_layout: None,
                item_type: None,
            },
            dynamic_layout: OnceCell::new(),
        });

        Ok(Self {
            layouts: builder.layouts.into_boxed_slice(),
            ids: builder.ids,
            opaque_value_id,
            opaque_cursor_id,
        })
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.layouts.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.layouts.is_empty()
    }

    #[inline]
    pub fn layout_id(&self, ty: &Type) -> Option<LayoutId> {
        self.ids.get(ty).copied()
    }

    #[inline]
    pub fn get(&self, id: LayoutId) -> &VmLayout {
        &self.layouts[id.0 as usize]
    }

    #[inline]
    pub fn try_get(&self, id: LayoutId) -> Option<&VmLayout> {
        self.layouts.get(id.0 as usize)
    }

    pub fn iter(&self) -> impl Iterator<Item = (LayoutId, &VmLayout)> {
        self.layouts
            .iter()
            .enumerate()
            .map(|(index, layout)| (LayoutId(index as u32), layout))
    }

    /// Appends `layout.borrow_nodes` node specs in pre-order for a borrow root.
    ///
    /// Index 0 of the emitted slice has `parent_delta = 0` (root); every child entry has a
    /// negative delta pointing to its immediate parent inside the same contiguous header array.
    pub fn populate_borrow_node_specs(&self, id: LayoutId, out: &mut Vec<BorrowNodeSpec>) {
        self.populate_borrow_specs_inner(id, 0, out);
    }

    fn populate_borrow_specs_inner(
        &self,
        id: LayoutId,
        parent_delta: i16,
        out: &mut Vec<BorrowNodeSpec>,
    ) {
        let root_pos = out.len();
        let layout = self.get(id);
        let root_coarse = layout.borrow_nodes <= 1
            && matches!(
                layout.kind,
                VmLayoutKind::Tuple { .. }
                    | VmLayoutKind::Record { .. }
                    | VmLayoutKind::Array { .. }
            );
        out.push(BorrowNodeSpec {
            parent_delta,
            coarse_leaf: root_coarse,
        });
        if layout.borrow_nodes <= 1 {
            return;
        }
        match &layout.kind {
            VmLayoutKind::Tuple { fields, .. } | VmLayoutKind::Record { fields, .. } => {
                for field in fields {
                    if field.borrow_node_offset == 0 {
                        continue;
                    }
                    let delta = -((out.len() - root_pos) as i16);
                    debug_assert_eq!(out.len() - root_pos, usize::from(field.borrow_node_offset));
                    self.populate_borrow_specs_inner(field.layout_id, delta, out);
                }
            }
            VmLayoutKind::Array {
                item,
                length,
                per_elem_borrow: true,
                ..
            } => {
                for _ in 0..*length {
                    let delta = -((out.len() - root_pos) as i16);
                    self.populate_borrow_specs_inner(*item, delta, out);
                }
            }
            VmLayoutKind::Option { .. }
            | VmLayoutKind::Result { .. }
            | VmLayoutKind::Variant { .. } => {
                // Single coarse payload child node invariant across variant changes.
                out.push(BorrowNodeSpec {
                    parent_delta: -1,
                    coarse_leaf: true,
                });
            }
            _ => {}
        }
        debug_assert_eq!(out.len() - root_pos, usize::from(layout.borrow_nodes));
    }
}

struct LayoutTableBuilder<'a> {
    linked_types: &'a [RuntimeType],
    native_context: &'a NativeOwnedContext,
    layouts: Vec<VmLayout>,
    ids: HashMap<Type, LayoutId>,
    in_progress: HashSet<Type>,
    ref_cache: HashMap<Type, bool>,
}

impl LayoutTableBuilder<'_> {
    fn intern(&mut self, ty: &Type) -> Result<LayoutId, BytecodeError> {
        if let Some(&id) = self.ids.get(ty) {
            return Ok(id);
        }
        if !self.in_progress.insert(ty.clone()) {
            return Err(BytecodeError::new(
                format!("recursive inline layout cycle detected for `{ty}`"),
                Span::default(),
            ));
        }
        let result = self.build_entry(ty);
        self.in_progress.remove(ty);
        let entry = result?;
        let id = LayoutId(u32::try_from(self.layouts.len()).map_err(|_| {
            BytecodeError::new("linked layout table exceeds u32 capacity", Span::default())
        })?);
        self.layouts.push(entry);
        self.ids.insert(ty.clone(), id);
        Ok(id)
    }

    fn build_entry(&mut self, ty: &Type) -> Result<VmLayout, BytecodeError> {
        match ty {
            Type::Unit => Ok(Self::primitive(ty, Layout::new::<()>(), VmLayoutKind::Unit)),
            Type::Bool => Ok(Self::primitive(
                ty,
                Layout::new::<bool>(),
                VmLayoutKind::Bool,
            )),
            Type::Integer(kind) => {
                let layout = match kind {
                    IntegerType::I8 => Layout::new::<i8>(),
                    IntegerType::I16 => Layout::new::<i16>(),
                    IntegerType::I32 => Layout::new::<i32>(),
                    IntegerType::I64 => Layout::new::<i64>(),
                    IntegerType::I128 => Layout::new::<i128>(),
                    IntegerType::Isize => Layout::new::<isize>(),
                    IntegerType::U8 => Layout::new::<u8>(),
                    IntegerType::U16 => Layout::new::<u16>(),
                    IntegerType::U32 => Layout::new::<u32>(),
                    IntegerType::U64 => Layout::new::<u64>(),
                    IntegerType::U128 => Layout::new::<u128>(),
                    IntegerType::Usize => Layout::new::<usize>(),
                };
                Ok(Self::primitive(ty, layout, VmLayoutKind::Integer(*kind)))
            }
            Type::Float(kind) => {
                let layout = match kind {
                    FloatType::F32 => Layout::new::<f32>(),
                    FloatType::F64 => Layout::new::<f64>(),
                };
                Ok(Self::primitive(ty, layout, VmLayoutKind::Float(*kind)))
            }
            Type::Char => Ok(Self::primitive(
                ty,
                Layout::new::<char>(),
                VmLayoutKind::Char,
            )),
            Type::String => Ok(VmLayout {
                ty: ty.clone(),
                size: checked_size(size_of::<super::super::VmString>())?,
                align: checked_align(align_of::<super::super::VmString>())?,
                drop_bits: 1,
                borrow_nodes: 1,
                flags: LayoutFlags::NEEDS_DROP,
                kind: VmLayoutKind::String,
                dynamic_layout: OnceCell::new(),
            }),
            Type::Str => Ok(VmLayout {
                ty: ty.clone(),
                size: 0,
                align: 1,
                drop_bits: 0,
                borrow_nodes: 1,
                flags: LayoutFlags::empty(),
                kind: VmLayoutKind::Str,
                dynamic_layout: OnceCell::new(),
            }),
            Type::Reference {
                mutable: false,
                inner,
            } if matches!(inner.as_ref(), Type::Str) => Ok(VmLayout {
                ty: ty.clone(),
                size: checked_size(size_of::<super::super::borrow::VmStrRef>())?,
                align: checked_align(align_of::<super::super::borrow::VmStrRef>())?,
                drop_bits: 1,
                borrow_nodes: 1,
                flags: LayoutFlags::COPY
                    .union(LayoutFlags::NEEDS_DROP)
                    .union(LayoutFlags::CONTAINS_REFS),
                kind: VmLayoutKind::StrRef,
                dynamic_layout: OnceCell::new(),
            }),
            Type::Reference { mutable, inner } if matches!(inner.as_ref(), Type::Slice(_)) => {
                let Type::Slice(element) = inner.as_ref() else {
                    unreachable!()
                };
                let item_id = self.intern(element)?;
                let item_layout = self.layouts[item_id.0 as usize].alloc_layout()?;
                let stride = checked_size(item_layout.pad_to_align().size())?;
                let mut flags = LayoutFlags::NEEDS_DROP.union(LayoutFlags::CONTAINS_REFS);
                if !*mutable {
                    flags = flags.union(LayoutFlags::COPY);
                }
                Ok(VmLayout {
                    ty: ty.clone(),
                    size: checked_size(size_of::<super::super::borrow::VmSliceRef>())?,
                    align: checked_align(align_of::<super::super::borrow::VmSliceRef>())?,
                    drop_bits: 1,
                    borrow_nodes: 1,
                    flags,
                    kind: VmLayoutKind::SliceRef {
                        mutable: *mutable,
                        item: item_id,
                        stride,
                    },
                    dynamic_layout: OnceCell::new(),
                })
            }
            Type::Reference { mutable, inner } => {
                let inner_id = self.intern(inner)?;
                let mut flags = LayoutFlags::NEEDS_DROP.union(LayoutFlags::CONTAINS_REFS);
                if !*mutable {
                    flags = flags.union(LayoutFlags::COPY);
                }
                // `VmRef` is 2 machine words: `{ target: NonNull<u8>, guard_tagged: usize }`.
                Ok(VmLayout {
                    ty: ty.clone(),
                    size: checked_size(size_of::<usize>() * 2)?,
                    align: checked_align(align_of::<usize>())?,
                    drop_bits: 1,
                    borrow_nodes: 1,
                    flags,
                    kind: VmLayoutKind::VmRef {
                        mutable: *mutable,
                        inner: inner_id,
                    },
                    dynamic_layout: OnceCell::new(),
                })
            }
            Type::Function { .. } => Ok(VmLayout {
                ty: ty.clone(),
                size: checked_size(size_of::<usize>())?,
                align: checked_align(align_of::<usize>())?,
                drop_bits: 1,
                borrow_nodes: 1,
                flags: LayoutFlags::NEEDS_DROP.union(LayoutFlags::CONTAINS_REFS),
                kind: VmLayoutKind::Callable,
                dynamic_layout: OnceCell::new(),
            }),
            Type::Tuple(elements) => self.build_tuple(ty, elements),
            Type::Array { element, length } => self.build_array(ty, element, *length),
            Type::Slice(element) => {
                let item = self.intern(element)?;
                let contains_refs = self.layouts[item.0 as usize].contains_refs();
                Ok(VmLayout {
                    ty: ty.clone(),
                    size: 0,
                    align: 1,
                    drop_bits: 0,
                    borrow_nodes: 1,
                    flags: if contains_refs {
                        LayoutFlags::CONTAINS_REFS
                    } else {
                        LayoutFlags::empty()
                    },
                    kind: VmLayoutKind::Slice { item },
                    dynamic_layout: OnceCell::new(),
                })
            }
            Type::Option(inner) => self.build_option(ty, inner),
            Type::Result(ok, err) => self.build_result(ty, ok, err),
            Type::Named { name, arguments } => self.build_named(ty, name, arguments),
            Type::ConstUsize(_) => Ok(Self::primitive(
                ty,
                Layout::new::<usize>(),
                VmLayoutKind::Integer(IntegerType::Usize),
            )),
            other => Err(BytecodeError::new(
                format!("cannot build VM layout for non-concrete type `{other}`"),
                Span::default(),
            )),
        }
    }

    fn primitive(ty: &Type, layout: Layout, kind: VmLayoutKind) -> VmLayout {
        VmLayout {
            ty: ty.clone(),
            size: layout.size() as u32,
            align: layout.align() as u16,
            drop_bits: 0,
            borrow_nodes: 1,
            flags: LayoutFlags::COPY.union(LayoutFlags::BITWISE_COPY),
            kind,
            dynamic_layout: OnceCell::new(),
        }
    }

    fn build_tuple(&mut self, ty: &Type, elements: &[Type]) -> Result<VmLayout, BytecodeError> {
        let field_specs: Vec<(String, Type)> = elements
            .iter()
            .enumerate()
            .map(|(index, element)| (index.to_string(), element.clone()))
            .collect();
        let composed = self.compose_fields(&field_specs, None)?;
        Ok(VmLayout {
            ty: ty.clone(),
            size: checked_size(composed.layout.size())?,
            align: checked_align(composed.layout.align())?,
            drop_bits: composed.drop_bits,
            borrow_nodes: composed.borrow_nodes,
            flags: composed.flags,
            kind: VmLayoutKind::Tuple {
                fields: composed.fields.into_boxed_slice(),
                has_header_bit: composed.has_header_bit,
            },
            dynamic_layout: OnceCell::new(),
        })
    }

    fn build_array(
        &mut self,
        ty: &Type,
        element: &Type,
        length: usize,
    ) -> Result<VmLayout, BytecodeError> {
        let item_id = self.intern(element)?;
        let item = &self.layouts[item_id.0 as usize];
        let item_layout = item.alloc_layout()?;
        let stride = item_layout.pad_to_align().size();
        let size = stride.checked_mul(length).ok_or_else(|| {
            BytecodeError::new("array layout exceeds address space", Span::default())
        })?;
        let copy = item.is_copy();
        let bitwise_copy = item.is_bitwise_copy();
        let item_needs_drop = item.needs_drop();
        let item_borrow_nodes = usize::from(item.borrow_nodes);
        let needs_drop = item_needs_drop && length > 0;
        let contains_refs = item.contains_refs() && length > 0;
        let drop_bits = if !needs_drop {
            0
        } else if length <= 64 {
            length as u16
        } else {
            1
        };
        let per_elem_borrow = length > 0
            && length <= 16
            && length
                .checked_mul(item_borrow_nodes)
                .and_then(|n| n.checked_add(1))
                .is_some_and(|total| total <= 64);
        let borrow_nodes = if per_elem_borrow {
            1 + (length as u16) * (item_borrow_nodes as u16)
        } else {
            1
        };
        let mut flags = LayoutFlags::empty();
        if copy {
            flags = flags.union(LayoutFlags::COPY);
        }
        if bitwise_copy {
            flags = flags.union(LayoutFlags::BITWISE_COPY);
        }
        if needs_drop {
            flags = flags.union(LayoutFlags::NEEDS_DROP);
        }
        if contains_refs {
            flags = flags.union(LayoutFlags::CONTAINS_REFS);
        }
        Ok(VmLayout {
            ty: ty.clone(),
            size: checked_size(size)?,
            align: checked_align(item_layout.align())?,
            drop_bits,
            borrow_nodes,
            flags,
            kind: VmLayoutKind::Array {
                item: item_id,
                length,
                stride: checked_size(stride)?,
                per_elem_borrow,
            },
            dynamic_layout: OnceCell::new(),
        })
    }

    fn build_option(&mut self, ty: &Type, inner: &Type) -> Result<VmLayout, BytecodeError> {
        let item_id = self.intern(inner)?;
        let item = &self.layouts[item_id.0 as usize];
        let item_layout = item.alloc_layout()?;
        let (layout, item_offset) = Layout::new::<u8>().extend(item_layout).map_err(|_| {
            BytecodeError::new("option layout exceeds address space", Span::default())
        })?;
        let layout = layout.pad_to_align();
        let mut flags = LayoutFlags::empty();
        if item.is_copy() {
            flags = flags.union(LayoutFlags::COPY);
        }
        if item.is_bitwise_copy() {
            flags = flags.union(LayoutFlags::BITWISE_COPY);
        }
        let needs_drop = item.needs_drop();
        if needs_drop {
            flags = flags.union(LayoutFlags::NEEDS_DROP);
        }
        if item.contains_refs() {
            flags = flags.union(LayoutFlags::CONTAINS_REFS);
        }
        Ok(VmLayout {
            ty: ty.clone(),
            size: checked_size(layout.size())?,
            align: checked_align(layout.align())?,
            drop_bits: u16::from(needs_drop),
            borrow_nodes: 2,
            flags,
            kind: VmLayoutKind::Option {
                item: item_id,
                item_offset: checked_size(item_offset)?,
            },
            dynamic_layout: OnceCell::new(),
        })
    }

    fn build_result(
        &mut self,
        ty: &Type,
        ok: &Type,
        err: &Type,
    ) -> Result<VmLayout, BytecodeError> {
        let ok_id = self.intern(ok)?;
        let err_id = self.intern(err)?;
        let ok_layout = self.layouts[ok_id.0 as usize].alloc_layout()?;
        let err_layout = self.layouts[err_id.0 as usize].alloc_layout()?;
        let payload_size = ok_layout.size().max(err_layout.size());
        let payload_align = ok_layout.align().max(err_layout.align());
        let payload = Layout::from_size_align(payload_size, payload_align).map_err(|_| {
            BytecodeError::new("result layout exceeds address space", Span::default())
        })?;
        let (layout, payload_offset) = Layout::new::<u32>().extend(payload).map_err(|_| {
            BytecodeError::new("result layout exceeds address space", Span::default())
        })?;
        let layout = layout.pad_to_align();
        let ok_entry = &self.layouts[ok_id.0 as usize];
        let err_entry = &self.layouts[err_id.0 as usize];
        let copy = ok_entry.is_copy() && err_entry.is_copy();
        let bitwise_copy = ok_entry.is_bitwise_copy() && err_entry.is_bitwise_copy();
        let needs_drop = ok_entry.needs_drop() || err_entry.needs_drop();
        let contains_refs = ok_entry.contains_refs() || err_entry.contains_refs();
        let mut flags = LayoutFlags::empty();
        if copy {
            flags = flags.union(LayoutFlags::COPY);
        }
        if bitwise_copy {
            flags = flags.union(LayoutFlags::BITWISE_COPY);
        }
        if needs_drop {
            flags = flags.union(LayoutFlags::NEEDS_DROP);
        }
        if contains_refs {
            flags = flags.union(LayoutFlags::CONTAINS_REFS);
        }
        Ok(VmLayout {
            ty: ty.clone(),
            size: checked_size(layout.size())?,
            align: checked_align(layout.align())?,
            drop_bits: u16::from(needs_drop),
            borrow_nodes: 2,
            flags,
            kind: VmLayoutKind::Result {
                ok: ok_id,
                err: err_id,
                payload_offset: checked_size(payload_offset)?,
            },
            dynamic_layout: OnceCell::new(),
        })
    }

    fn build_named(
        &mut self,
        ty: &Type,
        name: &str,
        arguments: &[Type],
    ) -> Result<VmLayout, BytecodeError> {
        if let Some((type_id, definition)) =
            self.linked_types
                .iter()
                .enumerate()
                .find(|(_, def)| match def {
                    RuntimeType::Struct(s) => {
                        s.name == name && s.generic_parameters.len() == arguments.len()
                    }
                    RuntimeType::Enum(e) => {
                        e.name == name && e.generic_parameters.len() == arguments.len()
                    }
                })
        {
            match definition {
                RuntimeType::Struct(def) if !def.opaque_native => {
                    let bindings: HashMap<String, Type> = def
                        .generic_parameters
                        .iter()
                        .zip(arguments)
                        .map(|(p, a)| (p.name.clone(), a.clone()))
                        .collect();
                    let field_specs: Vec<(String, Type)> = def
                        .fields
                        .iter()
                        .map(|f| (f.name.clone(), f.type_annotation.substitute(&bindings)))
                        .collect();
                    let declared_copy = self.native_context.type_is_copy(ty);
                    let composed = self.compose_fields(&field_specs, Some(declared_copy))?;
                    return Ok(VmLayout {
                        ty: ty.clone(),
                        size: checked_size(composed.layout.size())?,
                        align: checked_align(composed.layout.align())?,
                        drop_bits: composed.drop_bits,
                        borrow_nodes: composed.borrow_nodes,
                        flags: composed.flags,
                        kind: VmLayoutKind::Record {
                            type_id,
                            name: def.name.clone(),
                            fields: composed.fields.into_boxed_slice(),
                            has_header_bit: composed.has_header_bit,
                        },
                        dynamic_layout: OnceCell::new(),
                    });
                }
                RuntimeType::Enum(def) => {
                    if let Some(builtin) =
                        rils_frontend::standard_library::BuiltinEnumDeclaration::named(&def.name)
                        && builtin.native_branch(0).is_some()
                    {
                        if arguments.len() == 1 {
                            return self.build_option(ty, &arguments[0]);
                        }
                        if arguments.len() == 2 {
                            return self.build_result(ty, &arguments[0], &arguments[1]);
                        }
                    }
                    return self.build_enum(ty, type_id, def, arguments);
                }
                RuntimeType::Struct(_) => {}
            }
        }

        // Builtin / opaque / sequence / host types.
        // In Stage 3, Sequence/RustLeaf/Opaque slots store inline `Value` handles
        // until Stage 4 migrates stdlib containers to raw `RawNativeFn` slots.
        if let Ok(dynamic) = self.native_context.layout(ty) {
            let contains_refs = self.type_contains_refs(ty);
            if dynamic.is_sequence() {
                let mut flags = LayoutFlags::NEEDS_DROP;
                if contains_refs {
                    flags = flags.union(LayoutFlags::CONTAINS_REFS);
                }
                let cell = OnceCell::new();
                let _ = cell.set(dynamic.clone());
                if let Some(kind) = VmCollectionKind::from_type_name(name, arguments.len()) {
                    return Ok(VmLayout {
                        ty: ty.clone(),
                        size: checked_size(size_of::<VmCollection>())?,
                        align: checked_align(align_of::<VmCollection>())?,
                        drop_bits: 1,
                        borrow_nodes: 1,
                        flags,
                        kind: VmLayoutKind::VmCollection {
                            kind,
                            entry_layout: None,
                            key_layout: None,
                            val_layout: None,
                            item_type: dynamic.sequence_item_type().cloned(),
                        },
                        dynamic_layout: cell,
                    });
                }
                return Ok(VmLayout {
                    ty: ty.clone(),
                    size: checked_size(size_of::<Value>())?,
                    align: checked_align(align_of::<Value>())?,
                    drop_bits: 1,
                    borrow_nodes: 1,
                    flags,
                    kind: VmLayoutKind::Sequence {
                        item_type: dynamic.sequence_item_type().cloned(),
                    },
                    dynamic_layout: cell,
                });
            }
            if VmCursor::is_cursor_type_name(name) {
                let mut flags = LayoutFlags::NEEDS_DROP;
                if contains_refs {
                    flags = flags.union(LayoutFlags::CONTAINS_REFS);
                }
                let item_type = if arguments.len() == 2 {
                    Some(Type::Tuple(vec![
                        arguments[0].clone(),
                        arguments[1].clone(),
                    ]))
                } else {
                    arguments.first().cloned()
                };
                let cell = OnceCell::new();
                let _ = cell.set(dynamic);
                return Ok(VmLayout {
                    ty: ty.clone(),
                    size: checked_size(size_of::<VmCursor>())?,
                    align: checked_align(align_of::<VmCursor>())?,
                    drop_bits: 1,
                    borrow_nodes: 1,
                    flags,
                    kind: VmLayoutKind::VmCursor {
                        item_layout: None,
                        item_type,
                    },
                    dynamic_layout: cell,
                });
            }
            let copy = dynamic.is_copy();
            let mut flags = LayoutFlags::NEEDS_DROP;
            if copy {
                flags = flags.union(LayoutFlags::COPY);
            }
            if contains_refs {
                flags = flags.union(LayoutFlags::CONTAINS_REFS);
            }
            let cell = OnceCell::new();
            let _ = cell.set(dynamic);
            return Ok(VmLayout {
                ty: ty.clone(),
                size: checked_size(size_of::<Value>())?,
                align: checked_align(align_of::<Value>())?,
                drop_bits: 1,
                borrow_nodes: 1,
                flags,
                kind: VmLayoutKind::RustLeaf,
                dynamic_layout: cell,
            });
        }

        if let Some(host) = self
            .native_context
            .hosts
            .iter()
            .find(|host| host.name == name)
        {
            let mut flags = LayoutFlags::NEEDS_DROP;
            if host.copy {
                flags = flags.union(LayoutFlags::COPY);
            }
            return Ok(VmLayout {
                ty: ty.clone(),
                size: checked_size(size_of::<Rc<HostObject>>())?,
                align: checked_align(align_of::<Rc<HostObject>>())?,
                drop_bits: 1,
                borrow_nodes: 1,
                flags,
                kind: VmLayoutKind::Host {
                    name: host.name.clone(),
                },
                dynamic_layout: OnceCell::new(),
            });
        }

        // Remaining runtime-only opaque builtin values (e.g. builtin iterators without a DynamicLayout).
        if rils_builtins::builtin(name).is_none() {
            return Err(BytecodeError::new(
                format!("unknown type `{name}`"),
                Span::default(),
            ));
        }
        let copy = self.native_context.type_is_copy(ty);
        let contains_refs = self.type_contains_refs(ty);
        let mut flags = LayoutFlags::NEEDS_DROP;
        if copy {
            flags = flags.union(LayoutFlags::COPY);
        }
        if contains_refs {
            flags = flags.union(LayoutFlags::CONTAINS_REFS);
        }
        Ok(VmLayout {
            ty: ty.clone(),
            size: checked_size(size_of::<Value>())?,
            align: checked_align(align_of::<Value>())?,
            drop_bits: 1,
            borrow_nodes: 1,
            flags,
            kind: VmLayoutKind::Opaque,
            dynamic_layout: OnceCell::new(),
        })
    }

    fn build_enum(
        &mut self,
        ty: &Type,
        type_id: usize,
        def: &crate::value::EnumType,
        arguments: &[Type],
    ) -> Result<VmLayout, BytecodeError> {
        let bindings: HashMap<String, Type> = def
            .generic_parameters
            .iter()
            .zip(arguments)
            .map(|(p, a)| (p.name.clone(), a.clone()))
            .collect();
        let mut variants = Vec::with_capacity(def.variants.len());
        let mut payload_size = 0usize;
        let mut payload_align = 1usize;
        let mut all_copy = true;
        let mut all_bitwise_copy = true;
        let mut any_needs_drop = false;
        let mut any_contains_refs = false;
        let mut max_payload_drop_bits: u16 = 0;

        for variant in &def.variants {
            let (variant_name, payload_id) = match variant {
                EnumVariant::Unit { name, .. } => (name.clone(), self.intern(&Type::Unit)?),
                EnumVariant::Tuple { name, fields, .. } => {
                    let field_types: Vec<Type> =
                        fields.iter().map(|f| f.substitute(&bindings)).collect();
                    let tuple_ty = Type::Tuple(field_types);
                    (name.clone(), self.intern(&tuple_ty)?)
                }
                EnumVariant::Record { name, fields, .. } => {
                    let field_specs: Vec<(String, Type)> = fields
                        .iter()
                        .map(|f| (f.name.clone(), f.type_annotation.substitute(&bindings)))
                        .collect();
                    let payload_id = self.intern_variant_record(ty, name, &field_specs)?;
                    (name.clone(), payload_id)
                }
            };
            let payload_entry = &self.layouts[payload_id.0 as usize];
            payload_size = payload_size.max(payload_entry.size as usize);
            payload_align = payload_align.max(usize::from(payload_entry.align));
            all_copy &= payload_entry.is_copy();
            all_bitwise_copy &= payload_entry.is_bitwise_copy();
            any_needs_drop |= payload_entry.needs_drop();
            any_contains_refs |= payload_entry.contains_refs();
            max_payload_drop_bits = max_payload_drop_bits.max(payload_entry.drop_bits);
            variants.push(VariantCaseLayout {
                name: variant_name,
                payload_layout: payload_id,
            });
        }

        let payload = Layout::from_size_align(payload_size, payload_align).map_err(|_| {
            BytecodeError::new("enum layout exceeds address space", Span::default())
        })?;
        let (layout, payload_offset) = Layout::new::<u32>().extend(payload).map_err(|_| {
            BytecodeError::new("enum layout exceeds address space", Span::default())
        })?;
        let layout = layout.pad_to_align();

        let declared_copy = self.native_context.type_is_copy(ty);
        let copy = all_copy && declared_copy;
        let bitwise_copy = all_bitwise_copy && declared_copy;
        let needs_drop = !copy || any_needs_drop;
        let drop_bits = if !needs_drop {
            0
        } else {
            1u16.checked_add(max_payload_drop_bits).ok_or_else(|| {
                BytecodeError::new("enum drop-flag bit count exceeds u16", Span::default())
            })?
        };
        let mut flags = LayoutFlags::empty();
        if copy {
            flags = flags.union(LayoutFlags::COPY);
        }
        if bitwise_copy {
            flags = flags.union(LayoutFlags::BITWISE_COPY);
        }
        if needs_drop {
            flags = flags.union(LayoutFlags::NEEDS_DROP);
        }
        if any_contains_refs {
            flags = flags.union(LayoutFlags::CONTAINS_REFS);
        }
        Ok(VmLayout {
            ty: ty.clone(),
            size: checked_size(layout.size())?,
            align: checked_align(layout.align())?,
            drop_bits,
            borrow_nodes: 2,
            flags,
            kind: VmLayoutKind::Variant {
                type_id,
                name: def.name.clone(),
                payload_offset: checked_size(payload_offset)?,
                variants: variants.into_boxed_slice(),
            },
            dynamic_layout: OnceCell::new(),
        })
    }

    fn intern_variant_record(
        &mut self,
        enum_ty: &Type,
        variant_name: &str,
        field_specs: &[(String, Type)],
    ) -> Result<LayoutId, BytecodeError> {
        let synthetic_ty = Type::named(format!("{enum_ty}::{variant_name}"));
        if let Some(&id) = self.ids.get(&synthetic_ty) {
            return Ok(id);
        }
        let composed = self.compose_fields(field_specs, None)?;
        let id = LayoutId(u32::try_from(self.layouts.len()).map_err(|_| {
            BytecodeError::new("linked layout table exceeds u32 capacity", Span::default())
        })?);
        self.layouts.push(VmLayout {
            ty: synthetic_ty.clone(),
            size: checked_size(composed.layout.size())?,
            align: checked_align(composed.layout.align())?,
            drop_bits: composed.drop_bits,
            borrow_nodes: composed.borrow_nodes,
            flags: composed.flags,
            kind: VmLayoutKind::Tuple {
                fields: composed.fields.into_boxed_slice(),
                has_header_bit: composed.has_header_bit,
            },
            dynamic_layout: OnceCell::new(),
        });
        self.ids.insert(synthetic_ty, id);
        Ok(id)
    }

    fn compose_fields(
        &mut self,
        field_specs: &[(String, Type)],
        declared_copy: Option<bool>,
    ) -> Result<ComposedFields, BytecodeError> {
        let mut layout = Layout::new::<()>();
        let mut fields = Vec::with_capacity(field_specs.len());
        let mut all_copy = true;
        let mut all_bitwise_copy = true;
        let mut any_needs_drop = false;
        let mut any_zero_drop_field = false;
        let mut any_contains_refs = false;
        let mut drop_bit_cursor = 0u16;
        let mut borrow_node_cursor: usize = 1;

        for (name, field_ty) in field_specs {
            let field_id = self.intern(field_ty)?;
            let field_entry = &self.layouts[field_id.0 as usize];
            let field_alloc = field_entry.alloc_layout()?;
            let (extended, offset) = layout.extend(field_alloc).map_err(|_| {
                BytecodeError::new(
                    format!("record field `{name}` exceeds address space"),
                    Span::default(),
                )
            })?;
            layout = extended;
            let field_drop_bits = field_entry.drop_bits;
            if field_drop_bits == 0 {
                any_zero_drop_field = true;
            }
            let drop_bit_offset = drop_bit_cursor;
            drop_bit_cursor = drop_bit_cursor.saturating_add(field_drop_bits);
            let field_borrow_nodes = usize::from(field_entry.borrow_nodes);
            let borrow_node_offset = borrow_node_cursor;
            borrow_node_cursor = borrow_node_cursor.saturating_add(field_borrow_nodes);
            all_copy &= field_entry.is_copy();
            all_bitwise_copy &= field_entry.is_bitwise_copy();
            any_needs_drop |= field_entry.needs_drop();
            any_contains_refs |= field_entry.contains_refs();
            fields.push(FieldLayout {
                name: name.clone(),
                offset: checked_size(offset)?,
                layout_id: field_id,
                drop_bit_offset,
                borrow_node_offset: borrow_node_offset as u16,
            });
        }
        let layout = layout.pad_to_align();
        let copy = declared_copy.map_or(all_copy, |declared| all_copy && declared);
        let bitwise_copy =
            declared_copy.map_or(all_bitwise_copy, |declared| all_bitwise_copy && declared);
        let needs_drop = !copy || any_needs_drop;
        let (drop_bits, has_header_bit) = if !needs_drop {
            (0, false)
        } else if !any_needs_drop {
            // Non-Copy struct/tuple with only Copy fields (or empty): single whole-alive bit.
            (1, true)
        } else if !copy && any_zero_drop_field {
            // Non-Copy struct/tuple mixing Copy fields and drop fields: reserve bit 0 as
            // whole-alive flag so moving a drop field leaves Copy fields readable while
            // moving the entire aggregate marks all fields moved.
            for field in &mut fields {
                field.drop_bit_offset = field.drop_bit_offset.saturating_add(1);
            }
            (drop_bit_cursor.saturating_add(1), true)
        } else {
            (drop_bit_cursor.max(1), false)
        };
        let borrow_nodes = if borrow_node_cursor <= 64 {
            borrow_node_cursor as u16
        } else {
            for field in &mut fields {
                field.borrow_node_offset = 0;
            }
            1
        };
        let mut flags = LayoutFlags::empty();
        if copy {
            flags = flags.union(LayoutFlags::COPY);
        }
        if bitwise_copy {
            flags = flags.union(LayoutFlags::BITWISE_COPY);
        }
        if needs_drop {
            flags = flags.union(LayoutFlags::NEEDS_DROP);
        }
        if any_contains_refs {
            flags = flags.union(LayoutFlags::CONTAINS_REFS);
        }
        Ok(ComposedFields {
            layout,
            fields,
            flags,
            drop_bits,
            has_header_bit,
            borrow_nodes,
        })
    }

    fn type_contains_refs(&mut self, ty: &Type) -> bool {
        let mut visited = HashSet::new();
        let mut visited_defs = HashSet::new();
        self.type_contains_refs_inner(ty, &mut visited, &mut visited_defs)
    }

    fn type_contains_refs_inner(
        &mut self,
        ty: &Type,
        visited: &mut HashSet<Type>,
        visited_defs: &mut HashSet<String>,
    ) -> bool {
        if let Some(&cached) = self.ref_cache.get(ty) {
            return cached;
        }
        if !visited.insert(ty.clone()) {
            return false;
        }
        let result = match ty {
            Type::Reference { .. } => true,
            Type::Tuple(items) => items
                .iter()
                .any(|item| self.type_contains_refs_inner(item, visited, visited_defs)),
            Type::Array { element, length } => {
                *length > 0 && self.type_contains_refs_inner(element, visited, visited_defs)
            }
            Type::Slice(element) | Type::Option(element) => {
                self.type_contains_refs_inner(element, visited, visited_defs)
            }
            Type::Result(ok, err) => {
                self.type_contains_refs_inner(ok, visited, visited_defs)
                    || self.type_contains_refs_inner(err, visited, visited_defs)
            }
            Type::Named { name, arguments } => {
                if matches!(name.as_str(), "Iter" | "core::iter::Iter")
                    || arguments
                        .iter()
                        .any(|arg| self.type_contains_refs_inner(arg, visited, visited_defs))
                {
                    true
                } else if let Some(def) = self.linked_types.iter().find(|def| match def {
                    RuntimeType::Struct(s) => {
                        s.name == *name && s.generic_parameters.len() == arguments.len()
                    }
                    RuntimeType::Enum(e) => {
                        e.name == *name && e.generic_parameters.len() == arguments.len()
                    }
                }) {
                    if !visited_defs.insert(name.clone()) {
                        false
                    } else {
                        let body_has_refs = match def {
                            RuntimeType::Struct(s) if !s.opaque_native => {
                                let bindings: HashMap<String, Type> = s
                                    .generic_parameters
                                    .iter()
                                    .zip(arguments)
                                    .map(|(p, a)| (p.name.clone(), a.clone()))
                                    .collect();
                                s.fields.iter().any(|field| {
                                    self.type_contains_refs_inner(
                                        &field.type_annotation.substitute(&bindings),
                                        visited,
                                        visited_defs,
                                    )
                                })
                            }
                            RuntimeType::Enum(e) => {
                                let bindings: HashMap<String, Type> = e
                                    .generic_parameters
                                    .iter()
                                    .zip(arguments)
                                    .map(|(p, a)| (p.name.clone(), a.clone()))
                                    .collect();
                                e.variants.iter().any(|variant| match variant {
                                    EnumVariant::Unit { .. } => false,
                                    EnumVariant::Tuple { fields, .. } => {
                                        fields.iter().any(|field| {
                                            self.type_contains_refs_inner(
                                                &field.substitute(&bindings),
                                                visited,
                                                visited_defs,
                                            )
                                        })
                                    }
                                    EnumVariant::Record { fields, .. } => {
                                        fields.iter().any(|field| {
                                            self.type_contains_refs_inner(
                                                &field.type_annotation.substitute(&bindings),
                                                visited,
                                                visited_defs,
                                            )
                                        })
                                    }
                                })
                            }
                            RuntimeType::Struct(_) => false,
                        };
                        visited_defs.remove(name);
                        body_has_refs
                    }
                } else {
                    false
                }
            }
            _ => false,
        };
        visited.remove(ty);
        if result || visited_defs.is_empty() {
            self.ref_cache.insert(ty.clone(), result);
        }
        result
    }
}

struct ComposedFields {
    layout: Layout,
    fields: Vec<FieldLayout>,
    flags: LayoutFlags,
    drop_bits: u16,
    has_header_bit: bool,
    borrow_nodes: u16,
}

fn checked_size(size: usize) -> Result<u32, BytecodeError> {
    u32::try_from(size)
        .map_err(|_| BytecodeError::new("layout size exceeds u32 capacity", Span::default()))
}

fn checked_align(align: usize) -> Result<u16, BytecodeError> {
    u16::try_from(align)
        .map_err(|_| BytecodeError::new("layout alignment exceeds u16 capacity", Span::default()))
}
