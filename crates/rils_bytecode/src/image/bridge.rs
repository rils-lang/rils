//! Boundary codec converting between raw linear `VmStack` slots and `rils_execution::Value`.
//!
//! Used exclusively at boundaries (`VmInstance` public `Value` API, `CallNative`, `CallImport`,
//! non-numeric trait fallback, and `0b01` dynamic container references). Pure VM execution never
//! touches this module.

use std::{any::Any, ptr, rc::Rc};

use rils_execution::{
    environment::{AssignError, StorageSlot},
    numeric,
    value::{
        Declaration, EnumType, ExternalReference, HostObject, ReferenceValue, StructType, Value,
        borrowed::{Read, with_raw_read},
        dynamic_option, dynamic_result,
        native_instance::{NativeEnumVariant, NativeInstancePlace},
        record_codec::NativeRecordCodec,
    },
};
use rils_native::LayoutId;
use rils_value::DynamicPathStep;

use crate::{
    ast::{EnumVariant, NamedField},
    types::{FloatType, IntegerType, Type},
};

use super::{
    RuntimeType, VmLayoutKind, VmString,
    borrow::{
        BorrowHeader, DynamicRefGuard, VmCallable, VmCallableData, VmRef, VmRefKind, VmSliceRef,
        VmStrRef,
    },
    containers::{
        RawCollectionCell, RawCollectionData, VmCollection, VmCollectionKind, VmCursor,
        VmCursorState,
    },
    instance::LinkedBytecodeInner,
    raw_ops,
};

/// External reference wrapper keeping a linear `VmRef`'s `BorrowHeader` active while
/// stored inside a `Value`-backed container (`Vec<&T>`, `HashMap`, `Box`, `CallNative`, etc.).
pub(in crate::image) struct VmRefExternalBridge {
    pub(in crate::image) vm_ref: VmRef,
    pub(in crate::image) inner_layout: LayoutId,
    pub(in crate::image) linked: Rc<LinkedBytecodeInner>,
}

impl Drop for VmRefExternalBridge {
    fn drop(&mut self) {
        // SAFETY: `VmRefExternalBridge` owns one live borrow count on `self.vm_ref`.
        unsafe { self.vm_ref.drop_ref() };
    }
}

impl ExternalReference for VmRefExternalBridge {
    fn snapshot(&self) -> Result<Value, String> {
        unsafe {
            slot_to_value_mode(
                self.vm_ref.target.as_ptr(),
                self.inner_layout,
                SlotReadMode::Snapshot,
                &self.linked,
            )
        }
    }

    fn read_copy(&self, mutable: bool) -> Result<Value, String> {
        let layouts = &self.linked.layout_table;
        let ptr = self.vm_ref.target.as_ptr();
        if !unsafe { raw_ops::is_runtime_copy(ptr, self.inner_layout, layouts) } {
            return Err("cannot move a non-Copy value out of a reference".into());
        }
        if !mutable && unsafe { raw_ops::contains_mutable_ref(ptr, self.inner_layout, layouts) } {
            return Err("cannot extract a mutable reference through a shared reference".into());
        }
        self.snapshot()
    }

    fn clone_value(&self, mutable: bool) -> Result<Value, String> {
        let value = self.snapshot()?;
        if !mutable && value.contains_mutable_reference() {
            return Err("cannot extract a mutable reference through a shared reference".into());
        }
        value.clone_owned()
    }

    fn write(&self, value: Value) -> Result<(), AssignError> {
        if !self.vm_ref.is_mutable() {
            return Err(AssignError::Immutable);
        }
        if let Some(header) = unsafe { self.vm_ref.stack_header() }
            && !unsafe { BorrowHeader::can_overwrite(header) }
        {
            return Err(AssignError::BorrowedTarget);
        }
        let layouts = &self.linked.layout_table;
        let dst = self.vm_ref.target.as_ptr();
        if unsafe { raw_ops::has_active_dynamic_borrows(dst, self.inner_layout, layouts) } {
            return Err(AssignError::BorrowedTarget);
        }
        let target_ty = layouts.get(self.inner_layout).ty.clone();
        // Stage into temporary aligned buffer so failed conversion preserves the old target value.
        let vm_layout = layouts.get(self.inner_layout);
        let mut temp_buf = AlignedTemp::new(vm_layout.size as usize, usize::from(vm_layout.align))
            .map_err(|_| AssignError::Undefined)?;
        unsafe {
            value_to_slot(value, temp_buf.ptr(), self.inner_layout, &self.linked)
                .map_err(|_| AssignError::TypeMismatch(target_ty.clone()))?;
        }
        let target_depth = unsafe { self.vm_ref.frame_depth() };
        if unsafe {
            raw_ops::check_no_ref_escape(temp_buf.ptr(), self.inner_layout, target_depth, layouts)
                .is_err()
        } {
            unsafe { raw_ops::drop_fully_initialized(temp_buf.ptr(), self.inner_layout, layouts) };
            return Err(AssignError::ReferenceEscape);
        }
        unsafe {
            raw_ops::drop_fully_initialized(dst, self.inner_layout, layouts);
            if vm_layout.size > 0 {
                ptr::copy_nonoverlapping(temp_buf.ptr(), dst, vm_layout.size as usize);
            }
        }
        Ok(())
    }

    fn reborrow(&self, mutable: bool) -> Result<Rc<dyn ExternalReference>, String> {
        let next = unsafe { self.vm_ref.reborrow(mutable) }.map_err(str::to_owned)?;
        Ok(Rc::new(Self {
            vm_ref: next,
            inner_layout: self.inner_layout,
            linked: Rc::clone(&self.linked),
        }))
    }

    fn referent_type(&self) -> Result<Type, String> {
        Ok(self.linked.layout_table.get(self.inner_layout).ty.clone())
    }

    fn frame_depth(&self) -> u16 {
        unsafe { self.vm_ref.frame_depth() }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

struct AlignedTemp {
    ptr: ptr::NonNull<u8>,
    layout: Option<std::alloc::Layout>,
}

impl AlignedTemp {
    fn new(size: usize, align: usize) -> Result<Self, String> {
        if size == 0 {
            return Ok(Self {
                ptr: ptr::NonNull::dangling(),
                layout: None,
            });
        }
        let layout = std::alloc::Layout::from_size_align(size, align.max(1))
            .map_err(|_| "temp layout overflow".to_owned())?;
        let raw = unsafe { std::alloc::alloc(layout) };
        let ptr = ptr::NonNull::new(raw).ok_or_else(|| "temp allocation failed".to_owned())?;
        Ok(Self {
            ptr,
            layout: Some(layout),
        })
    }

    fn ptr(&mut self) -> *mut u8 {
        self.ptr.as_ptr()
    }
}

impl Drop for AlignedTemp {
    fn drop(&mut self) {
        if let Some(layout) = self.layout {
            unsafe { std::alloc::dealloc(self.ptr.as_ptr(), layout) };
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::image) enum SlotReadMode {
    /// Moves ownership out of `ptr` (caller clears the source drop bit afterwards).
    Move,
    /// Reads a `Value` snapshot without moving (clones owned `String`/dynamic handles for borrow views).
    Snapshot,
}

/// Converts a fully-initialized raw VM slot at `ptr` into a `Value`.
///
/// # Safety
/// `ptr` must point to a fully initialized, aligned value of `layout_id`.
/// If `mode == SlotReadMode::Move`, the caller must NOT drop `ptr` afterwards (clear its drop bits).
pub(in crate::image) unsafe fn slot_to_value_mode(
    ptr: *const u8,
    layout_id: LayoutId,
    mode: SlotReadMode,
    linked: &Rc<LinkedBytecodeInner>,
) -> Result<Value, String> {
    let layouts = &linked.layout_table;
    let layout = layouts.get(layout_id);
    match &layout.kind {
        VmLayoutKind::Unit => Ok(Value::from(crate::value::native_unit())),
        VmLayoutKind::Bool => Ok(Value::from(crate::value::native_bool(unsafe {
            *ptr.cast::<bool>()
        }))),
        VmLayoutKind::Integer(kind) => Ok(read_integer_value(ptr, *kind)),
        VmLayoutKind::Float(FloatType::F32) => Ok(Value::from(numeric::native_f32(unsafe {
            *ptr.cast::<f32>()
        }))),
        VmLayoutKind::Float(FloatType::F64) => Ok(Value::from(numeric::native_f64(unsafe {
            *ptr.cast::<f64>()
        }))),
        VmLayoutKind::Char => Ok(Value::from(crate::value::native_char(unsafe {
            *ptr.cast::<char>()
        }))),
        VmLayoutKind::String => {
            let s = match mode {
                SlotReadMode::Move => unsafe { ptr::read(ptr.cast::<VmString>()) }.into_string(),
                SlotReadMode::Snapshot => unsafe { (*ptr.cast::<VmString>()).as_str().to_owned() },
            };
            Ok(Value::from(crate::value::native_string(s)))
        }
        VmLayoutKind::StrRef => {
            let str_ref = unsafe { *ptr.cast::<VmStrRef>() };
            let out = match str_ref.guard_kind() {
                None => Value::from_static_str(unsafe { str_ref.as_str() }),
                Some(VmRefKind::Dynamic(guard)) => {
                    let reference = unsafe { Rc::clone(&(*guard).reference) };
                    Value::from_reference(reference)
                }
                Some(_) => Value::from_static_str(unsafe { str_ref.as_str() }),
            };
            if mode == SlotReadMode::Move {
                unsafe { str_ref.drop_ref() };
            }
            Ok(out)
        }
        VmLayoutKind::SliceRef { item, stride, .. } => {
            let slice_ref = unsafe { *ptr.cast::<VmSliceRef>() };
            let out = match slice_ref.guard_kind() {
                VmRefKind::Dynamic(guard) => {
                    let reference = unsafe { Rc::clone(&(*guard).reference) };
                    let effective = if reference.mutable != slice_ref.is_mutable() {
                        Rc::new(reference.reborrow(slice_ref.is_mutable())?)
                    } else {
                        reference
                    };
                    Value::from_reference(effective)
                }
                _ => {
                    let item_ty = layouts.get(*item).ty.clone();
                    let seq_ty = Type::Named {
                        name: "Vec".into(),
                        arguments: vec![item_ty],
                    };
                    let dyn_layout = linked.native_context.layout(&seq_ty)?;
                    let item_dyn_layout = dyn_layout.sequence_item()?;
                    let mut codec = NativeRecordCodec::with_definitions(
                        &linked.native_context.structs,
                        &linked.native_context.enums,
                    );
                    let mut items = Vec::with_capacity(slice_ref.len);
                    for i in 0..slice_ref.len {
                        let elem_ptr =
                            unsafe { slice_ref.ptr.as_ptr().add(i * (*stride as usize)) };
                        let val = unsafe {
                            slot_to_value_mode(elem_ptr, *item, SlotReadMode::Snapshot, linked)?
                        };
                        items.push(codec.into_native(val, Rc::clone(&item_dyn_layout))?);
                    }
                    let seq = rils_value::DynamicValue::sequence(dyn_layout, items)?;
                    let seq_val =
                        rils_execution::value::native_instance::from_native(seq, Rc::new(codec))?;
                    let slot = Rc::new(std::cell::RefCell::new(StorageSlot::uninitialized(
                        slice_ref.is_mutable(),
                    )));
                    slot.borrow_mut().initialize(seq_val);
                    Value::from_reference(Rc::new(ReferenceValue::new_storage(
                        slot,
                        slice_ref.is_mutable(),
                    )))
                }
            };
            if mode == SlotReadMode::Move {
                unsafe { slice_ref.drop_ref() };
            }
            Ok(out)
        }
        VmLayoutKind::VmRef { inner, .. } => {
            let vm_ref = unsafe { *ptr.cast::<VmRef>() };
            match vm_ref.kind() {
                VmRefKind::Dynamic(guard) => {
                    let reference = unsafe { Rc::clone(&(*guard).reference) };
                    let effective = if reference.mutable != vm_ref.is_mutable() {
                        Rc::new(reference.reborrow(vm_ref.is_mutable())?)
                    } else {
                        reference
                    };
                    if mode == SlotReadMode::Move {
                        unsafe { vm_ref.drop_ref() };
                    }
                    Ok(Value::from_reference(effective))
                }
                VmRefKind::Static
                | VmRefKind::Stack(_)
                | VmRefKind::HeapTemp(_)
                | VmRefKind::Container(_) => {
                    let owned_ref = match mode {
                        SlotReadMode::Move => vm_ref,
                        SlotReadMode::Snapshot => unsafe { vm_ref.clone_ref() }?,
                    };
                    let mutable = owned_ref.is_mutable();
                    let bridge = Rc::new(VmRefExternalBridge {
                        vm_ref: owned_ref,
                        inner_layout: *inner,
                        linked: Rc::clone(linked),
                    });
                    Ok(Value::from_reference(Rc::new(
                        ReferenceValue::new_external(bridge, mutable),
                    )))
                }
            }
        }
        VmLayoutKind::Callable => {
            let callable = match mode {
                SlotReadMode::Move => unsafe { ptr::read(ptr.cast::<VmCallable>()) },
                SlotReadMode::Snapshot => unsafe { (*ptr.cast::<VmCallable>()).clone() },
            };
            Ok(Value::from_callable(callable.0))
        }
        VmLayoutKind::Host { .. } => {
            let host = match mode {
                SlotReadMode::Move => unsafe { ptr::read(ptr.cast::<Rc<HostObject>>()) },
                SlotReadMode::Snapshot => unsafe { Rc::clone(&*ptr.cast::<Rc<HostObject>>()) },
            };
            Ok(Value::HostObject(host))
        }
        VmLayoutKind::Sequence { .. } | VmLayoutKind::RustLeaf | VmLayoutKind::Opaque => match mode
        {
            SlotReadMode::Move => Ok(unsafe { ptr::read(ptr.cast::<Value>()) }),
            SlotReadMode::Snapshot => {
                let val = unsafe { &*ptr.cast::<Value>() };
                Ok(val.clone_owned().unwrap_or_else(|_| val.clone()))
            }
        },
        VmLayoutKind::VmCollection { entry_layout, .. } => {
            let dyn_layout = match layout.dynamic_layout() {
                Some(l) => Rc::clone(l),
                None => linked.native_context.layout(&layout.ty)?,
            };
            let mut codec = NativeRecordCodec::with_definitions(
                &linked.native_context.structs,
                &linked.native_context.enums,
            );
            let col_ref = unsafe { &*ptr.cast::<VmCollection>() };
            let cell = col_ref.cell();
            let can_move_entries = mode == SlotReadMode::Move
                && Rc::strong_count(cell) == 1
                && !cell.has_active_borrows();
            let entry_mode = if can_move_entries {
                SlotReadMode::Move
            } else {
                SlotReadMode::Snapshot
            };
            let len = unsafe { &*cell.data.get() }.len();
            let mut native_items = Vec::with_capacity(len);
            if len > 0 {
                let entry_id = entry_layout.ok_or_else(|| {
                    format!("collection `{}` has unresolved element layout", layout.ty)
                })?;
                let item_dyn_layout = dyn_layout.sequence_item()?;
                let data = unsafe { &*cell.data.get() };
                unsafe {
                    data.for_each_entry_ptr(|entry_ptr| {
                        let val = slot_to_value_mode(entry_ptr, entry_id, entry_mode, linked)?;
                        let dyn_val = codec.into_native(val, Rc::clone(&item_dyn_layout))?;
                        native_items.push(dyn_val);
                        Ok::<(), String>(())
                    })?;
                }
                if can_move_entries {
                    // Ownership of every element was moved into `native_items`; clear lengths
                    // so dropping `VmCollection` only frees backing allocations.
                    match unsafe { &mut *cell.data.get() } {
                        RawCollectionData::Vec(b) | RawCollectionData::Heap(b) => b.set_len_zero(),
                        RawCollectionData::Deque(d) => d.set_len_zero(),
                        RawCollectionData::HashMap(t) | RawCollectionData::HashSet(t) => {
                            t.entries.set_len_zero();
                            t.hashes.clear();
                        }
                        RawCollectionData::BTreeMap(o) | RawCollectionData::BTreeSet(o) => {
                            for chunk in &mut o.chunks {
                                chunk.set_len_zero();
                            }
                            o.total_len = 0;
                        }
                    }
                }
            }
            if mode == SlotReadMode::Move {
                unsafe { ptr::drop_in_place(ptr.cast_mut().cast::<VmCollection>()) };
            }
            let seq = rils_value::DynamicValue::sequence(dyn_layout, native_items)?;
            rils_execution::value::native_instance::from_native(seq, Rc::new(codec))
        }
        VmLayoutKind::VmCursor { item_layout, .. } => {
            if mode == SlotReadMode::Snapshot {
                let cursor = unsafe { &*ptr.cast::<VmCursor>() };
                if let VmCursorState::Dynamic(val) = &cursor.0 {
                    return Ok(val.clone_owned().unwrap_or_else(|_| val.as_ref().clone()));
                }
                return Err(format!("cannot snapshot active iterator `{}`", layout.ty));
            }
            let mut cursor = unsafe { ptr::read(ptr.cast::<VmCursor>()) };
            if let VmCursorState::Lazy(adapter) = &mut cursor.0 {
                let taken = std::mem::replace(
                    adapter,
                    Box::new(crate::image::containers::VmLazyAdapter::empty_dummy()),
                );
                return crate::image::containers::lazy_adapter_to_value(*taken, &layout.ty, linked);
            }
            if let VmCursorState::Dynamic(val) = &cursor.0 {
                return Ok(val.as_ref().clone());
            }
            let item_id = item_layout
                .ok_or_else(|| format!("iterator `{}` has unresolved item layout", layout.ty))?;
            let item_vm_layout = layouts.get(item_id);
            let mut codec = NativeRecordCodec::with_definitions(
                &linked.native_context.structs,
                &linked.native_context.enums,
            );
            let item_dyn_layout = match item_vm_layout.dynamic_layout() {
                Some(l) => Rc::clone(l),
                None => linked.native_context.layout(&item_vm_layout.ty)?,
            };
            let mut items = Vec::new();
            let mut tmp = AlignedTemp::new(
                item_vm_layout.size as usize,
                usize::from(item_vm_layout.align),
            )?;
            while unsafe { cursor.next_into_slot(tmp.ptr(), item_id, linked)? } {
                let val =
                    unsafe { slot_to_value_mode(tmp.ptr(), item_id, SlotReadMode::Move, linked)? };
                items.push(codec.into_native(val, Rc::clone(&item_dyn_layout))?);
            }
            let native_cursor =
                rils_execution::value::NativeCursor::from_native(items, item_dyn_layout, codec)?;
            Value::from_cursor(layout.ty.clone(), native_cursor)
        }
        VmLayoutKind::Tuple { fields, .. } => {
            let mut values = Vec::with_capacity(fields.len());
            for field in fields {
                values.push(unsafe {
                    slot_to_value_mode(
                        ptr.add(field.offset as usize),
                        field.layout_id,
                        mode,
                        linked,
                    )?
                });
            }
            linked
                .native_context
                .storage()
                .construct_tuple(&layout.ty, values)
        }
        VmLayoutKind::Record { fields, .. } => {
            let mut values = Vec::with_capacity(fields.len());
            for field in fields {
                values.push(unsafe {
                    slot_to_value_mode(
                        ptr.add(field.offset as usize),
                        field.layout_id,
                        mode,
                        linked,
                    )?
                });
            }
            let cell = &linked.record_constructors[layout_id.0 as usize];
            let ctor = if let Some(cached) = cell.get() {
                cached
            } else {
                let bound = Rc::new(
                    linked
                        .native_context
                        .storage()
                        .bind_constructor(&layout.ty, None)?,
                );
                let _ = cell.set(bound);
                cell.get().expect("record constructor initialized")
            };
            ctor.construct(values)
        }
        VmLayoutKind::Array {
            item,
            length,
            stride,
            ..
        } => {
            let mut values = Vec::with_capacity(*length);
            for index in 0..*length {
                values.push(unsafe {
                    slot_to_value_mode(ptr.add(index * (*stride as usize)), *item, mode, linked)?
                });
            }
            linked
                .native_context
                .storage()
                .construct_array(&layout.ty, values)
        }
        VmLayoutKind::Option { item, item_offset } => {
            let tag = unsafe { *ptr };
            let payload = if tag == 1 {
                Some(unsafe {
                    slot_to_value_mode(ptr.add(*item_offset as usize), *item, mode, linked)?
                })
            } else {
                None
            };
            linked
                .native_context
                .storage()
                .construct_option(&layout.ty, payload)
        }
        VmLayoutKind::Result {
            ok,
            err,
            payload_offset,
        } => {
            let tag = unsafe { *ptr.cast::<u32>() };
            let off = *payload_offset as usize;
            let branch = match tag {
                0 => Ok(unsafe { slot_to_value_mode(ptr.add(off), *ok, mode, linked)? }),
                1 => Err(unsafe { slot_to_value_mode(ptr.add(off), *err, mode, linked)? }),
                _ => return Err("invalid Result discriminant".into()),
            };
            linked
                .native_context
                .storage()
                .construct_result(&layout.ty, branch)
        }
        VmLayoutKind::Variant {
            payload_offset,
            variants,
            ..
        } => {
            let tag = unsafe { *ptr.cast::<u32>() } as usize;
            let Some(case) = variants.get(tag) else {
                return Err("invalid enum discriminant".into());
            };
            let payload_ptr = unsafe { ptr.add(*payload_offset as usize) };
            let payload_layout = layouts.get(case.payload_layout);
            let values = match &payload_layout.kind {
                VmLayoutKind::Unit => Vec::new(),
                VmLayoutKind::Tuple { fields, .. } => {
                    let mut out = Vec::with_capacity(fields.len());
                    for field in fields {
                        out.push(unsafe {
                            slot_to_value_mode(
                                payload_ptr.add(field.offset as usize),
                                field.layout_id,
                                mode,
                                linked,
                            )?
                        });
                    }
                    out
                }
                _ => vec![unsafe {
                    slot_to_value_mode(payload_ptr, case.payload_layout, mode, linked)?
                }],
            };
            let ctor = {
                let mut cache = linked.variant_constructors.borrow_mut();
                if let Some(cached) = cache.get(&(layout_id, tag)) {
                    Rc::clone(cached)
                } else {
                    let bound = Rc::new(
                        linked
                            .native_context
                            .storage()
                            .bind_constructor(&layout.ty, Some(tag))?,
                    );
                    cache.insert((layout_id, tag), Rc::clone(&bound));
                    bound
                }
            };
            ctor.construct(values)
        }
        VmLayoutKind::Str => Err("cannot materialize unsized str value".into()),
        VmLayoutKind::Slice { .. } => Err("cannot materialize unsized slice value".into()),
    }
}

/// Unpacks a `Value` directly into uninitialized raw VM slot storage at `dst`.
///
/// Validates nominal struct/enum declaration identity across bytecode images.
///
/// # Safety
/// `dst` must point to uninitialized, properly aligned storage of `layouts.get(layout_id).size` bytes.
pub(in crate::image) unsafe fn value_to_slot(
    value: Value,
    dst: *mut u8,
    layout_id: LayoutId,
    linked: &Rc<LinkedBytecodeInner>,
) -> Result<(), String> {
    unsafe { value_to_slot_with_depth(value, dst, layout_id, linked, BorrowHeader::STATIC_DEPTH) }
}

/// Unpacks a `Value` into raw VM slot storage, assigning `default_ref_depth` to any
/// newly wrapped dynamic `ReferenceValue` that does not already carry an external frame depth.
///
/// # Safety
/// `dst` must point to uninitialized, properly aligned storage of `layouts.get(layout_id).size` bytes.
pub(in crate::image) unsafe fn value_to_slot_with_depth(
    value: Value,
    dst: *mut u8,
    layout_id: LayoutId,
    linked: &Rc<LinkedBytecodeInner>,
    default_ref_depth: u16,
) -> Result<(), String> {
    let layouts = &linked.layout_table;
    let layout = layouts.get(layout_id);
    match &layout.kind {
        VmLayoutKind::Unit => {
            if !value.is_unit() && Type::of_value(&value) != Some(Type::Unit) {
                return Err(format!("expected (), found {}", value.type_name()));
            }
            Ok(())
        }
        VmLayoutKind::Bool => {
            let b = value
                .get_cloned::<bool>()
                .map_err(|_| format!("expected bool, found {}", value.type_name()))?;
            unsafe { ptr::write(dst.cast::<bool>(), b) };
            Ok(())
        }
        VmLayoutKind::Integer(kind) => unsafe { write_integer_value(value, dst, *kind) },
        VmLayoutKind::Float(FloatType::F32) => {
            let v = numeric::f32_payload(&value)
                .or_else(|| value.get_cloned::<f32>().ok())
                .ok_or_else(|| format!("expected f32, found {}", value.type_name()))?;
            unsafe { ptr::write(dst.cast::<f32>(), v) };
            Ok(())
        }
        VmLayoutKind::Float(FloatType::F64) => {
            let v = numeric::f64_payload(&value)
                .or_else(|| value.get_cloned::<f64>().ok())
                .ok_or_else(|| format!("expected f64, found {}", value.type_name()))?;
            unsafe { ptr::write(dst.cast::<f64>(), v) };
            Ok(())
        }
        VmLayoutKind::Char => {
            let c = crate::value::char_payload(&value)
                .ok_or_else(|| format!("expected char, found {}", value.type_name()))?;
            unsafe { ptr::write(dst.cast::<char>(), c) };
            Ok(())
        }
        VmLayoutKind::String => {
            let s = crate::value::string_payload(&value)
                .ok_or_else(|| format!("expected string, found {}", value.type_name()))?;
            unsafe { ptr::write(dst.cast::<VmString>(), VmString::from_owned(s)) };
            Ok(())
        }
        VmLayoutKind::StrRef => {
            let reference = value
                .as_reference()
                .ok_or_else(|| format!("expected &str, found {}", value.type_name()))?;
            let str_ref = if reference.is_str_slice() {
                let (raw_ptr, len) = reference.with_str(|s| (s.as_ptr(), s.len()))?;
                let depth = if reference.is_static_reference() {
                    BorrowHeader::STATIC_DEPTH
                } else {
                    reference
                        .external_frame_depth()
                        .unwrap_or(default_ref_depth)
                };
                let guard = unsafe { DynamicRefGuard::new(reference, depth, None) }
                    .map_err(str::to_owned)?;
                let text = if len == 0 {
                    ""
                } else {
                    unsafe {
                        std::str::from_utf8_unchecked(std::slice::from_raw_parts(raw_ptr, len))
                    }
                };
                VmStrRef::new_dynamic(text, guard)
            } else {
                // Coerce `&string` ReferenceValue -> `&str`.
                let len = reference
                    .with_borrowed_target(|read| match read {
                        Read::Leaf(leaf) => leaf.with_rust::<String, _>(String::len).ok(),
                        _ => None,
                    })?
                    .ok_or_else(|| format!("expected &str, found {}", value.type_name()))?;
                let sliced = Rc::new(reference.slice_str(0, len)?);
                let (raw_ptr, slen) = sliced.with_str(|s| (s.as_ptr(), s.len()))?;
                let depth = reference
                    .external_frame_depth()
                    .unwrap_or(default_ref_depth);
                let guard =
                    unsafe { DynamicRefGuard::new(sliced, depth, None) }.map_err(str::to_owned)?;
                let text = if slen == 0 {
                    ""
                } else {
                    unsafe {
                        std::str::from_utf8_unchecked(std::slice::from_raw_parts(raw_ptr, slen))
                    }
                };
                VmStrRef::new_dynamic(text, guard)
            };
            unsafe { ptr::write(dst.cast::<VmStrRef>(), str_ref) };
            Ok(())
        }
        VmLayoutKind::SliceRef { mutable, .. } => {
            let reference = value
                .as_reference()
                .ok_or_else(|| format!("expected slice reference, found {}", value.type_name()))?;
            if *mutable && !reference.mutable {
                return Err("cannot pass an immutable reference where `&mut` is required".into());
            }
            let len = reference.with_borrowed_target(|read| match read {
                Read::View(view) => view
                    .sequence_len()
                    .ok()
                    .or_else(|| view.layout().ok().and_then(|l| l.field_count()))
                    .unwrap_or(0),
                _ => 0,
            })?;
            let depth = reference
                .external_frame_depth()
                .unwrap_or(default_ref_depth);
            let guard =
                unsafe { DynamicRefGuard::new(reference, depth, None) }.map_err(str::to_owned)?;
            let slice_ref = VmSliceRef::new_dynamic(len, guard, *mutable);
            unsafe { ptr::write(dst.cast::<VmSliceRef>(), slice_ref) };
            Ok(())
        }
        VmLayoutKind::VmRef { mutable, .. } => {
            let reference = value
                .as_reference()
                .ok_or_else(|| format!("expected reference, found {}", value.type_name()))?;
            if *mutable && !reference.mutable {
                return Err("cannot pass an immutable reference where `&mut` is required".into());
            }
            let vm_ref = if let Some(external) = reference.as_external()
                && let Some(bridge) = external.as_any().downcast_ref::<VmRefExternalBridge>()
            {
                unsafe { bridge.vm_ref.reborrow(*mutable) }.map_err(str::to_owned)?
            } else {
                let depth = reference
                    .external_frame_depth()
                    .unwrap_or(default_ref_depth);
                let guard = unsafe { DynamicRefGuard::new(reference, depth, None) }
                    .map_err(str::to_owned)?;
                VmRef::new_dynamic(guard, *mutable)
            };
            unsafe { ptr::write(dst.cast::<VmRef>(), vm_ref) };
            Ok(())
        }
        VmLayoutKind::Callable => {
            let data = value.as_callable::<VmCallableData>().ok_or_else(|| {
                format!("expected bytecode callable, found {}", value.type_name())
            })?;
            unsafe { ptr::write(dst.cast::<VmCallable>(), VmCallable(data)) };
            Ok(())
        }
        VmLayoutKind::Host { name } => {
            let Value::HostObject(host) = value else {
                return Err(format!("expected {name}, found {}", value.type_name()));
            };
            if host.type_definition.name != *name {
                return Err(format!(
                    "expected host type `{name}`, found `{}`",
                    host.type_definition.name
                ));
            }
            unsafe { ptr::write(dst.cast::<Rc<HostObject>>(), host) };
            Ok(())
        }
        VmLayoutKind::Sequence { .. } | VmLayoutKind::RustLeaf | VmLayoutKind::Opaque => {
            unsafe { ptr::write(dst.cast::<Value>(), value) };
            Ok(())
        }
        VmLayoutKind::VmCollection {
            kind, entry_layout, ..
        } => {
            let Value::Dynamic(object) = value else {
                return Err(format!(
                    "expected {}, found {}",
                    layout.ty,
                    value.type_name()
                ));
            };
            let entry_id = entry_layout.unwrap_or_else(|| layouts.opaque_value_layout());
            let mut data = RawCollectionData::new_empty(*kind, entry_id, layouts);
            let elem_codec = object
                .descriptor()
                .metadata::<NativeRecordCodec>()
                .unwrap_or_else(|| {
                    Rc::new(NativeRecordCodec::with_definitions(
                        &linked.native_context.structs,
                        &linked.native_context.enums,
                    ))
                });
            let owned = object.with_mut(|payload| payload.view_mut().drain_sequence())??;
            let entry_vm_layout = layouts.get(entry_id);
            let mut tmp = AlignedTemp::new(
                entry_vm_layout.size as usize,
                usize::from(entry_vm_layout.align),
            )?;
            for item in owned {
                let dyn_item = item?;
                let val = elem_codec.from_native(dyn_item)?;
                if let Err(err) = unsafe {
                    value_to_slot_with_depth(val, tmp.ptr(), entry_id, linked, default_ref_depth)
                } {
                    match &mut data {
                        RawCollectionData::Vec(b) | RawCollectionData::Heap(b) => unsafe {
                            b.drop_all(layouts)
                        },
                        RawCollectionData::Deque(d) => unsafe { d.drop_all(layouts) },
                        RawCollectionData::HashMap(t) | RawCollectionData::HashSet(t) => {
                            t.drop_all(layouts)
                        }
                        RawCollectionData::BTreeMap(o) | RawCollectionData::BTreeSet(o) => {
                            o.drop_all(layouts)
                        }
                    }
                    return Err(err);
                }
                unsafe {
                    match &mut data {
                        RawCollectionData::Vec(b) | RawCollectionData::Heap(b) => {
                            b.push_raw(tmp.ptr());
                        }
                        RawCollectionData::Deque(d) => d.push_back_raw(tmp.ptr()),
                        RawCollectionData::HashMap(t) | RawCollectionData::HashSet(t) => {
                            t.entries.push_raw(tmp.ptr());
                            t.indexed = false;
                        }
                        RawCollectionData::BTreeMap(o) | RawCollectionData::BTreeSet(o) => {
                            o.push_sorted_back(tmp.ptr(), layouts);
                        }
                    }
                }
            }
            let _ = VmCollectionKind::Vec;
            let col = VmCollection(RawCollectionCell::new(
                data,
                Rc::clone(&linked.layout_table),
            ));
            unsafe { ptr::write(dst.cast::<VmCollection>(), col) };
            Ok(())
        }
        VmLayoutKind::VmCursor { .. } => {
            unsafe {
                ptr::write(
                    dst.cast::<VmCursor>(),
                    VmCursor::new(VmCursorState::Dynamic(Box::new(value))),
                );
            }
            Ok(())
        }
        VmLayoutKind::Tuple { fields, .. } => {
            let Value::Dynamic(object) = value else {
                return Err(format!(
                    "expected {}, found {}",
                    layout.ty,
                    value.type_name()
                ));
            };
            let place = NativeInstancePlace::new(object)?;
            for (index, field) in fields.iter().enumerate() {
                let child = match place
                    .project(DynamicPathStep::Field(index))
                    .and_then(|p| p.take())
                {
                    Ok(v) => v,
                    Err(err) => {
                        for prev in fields[..index].iter().rev() {
                            unsafe {
                                raw_ops::drop_fully_initialized(
                                    dst.add(prev.offset as usize),
                                    prev.layout_id,
                                    layouts,
                                );
                            }
                        }
                        return Err(err);
                    }
                };
                if let Err(err) = unsafe {
                    value_to_slot_with_depth(
                        child,
                        dst.add(field.offset as usize),
                        field.layout_id,
                        linked,
                        default_ref_depth,
                    )
                } {
                    for prev in fields[..index].iter().rev() {
                        unsafe {
                            raw_ops::drop_fully_initialized(
                                dst.add(prev.offset as usize),
                                prev.layout_id,
                                layouts,
                            );
                        }
                    }
                    return Err(err);
                }
            }
            Ok(())
        }
        VmLayoutKind::Record {
            type_id, fields, ..
        } => {
            verify_struct_owner(&value, *type_id, linked)?;
            let Value::Dynamic(object) = value else {
                return Err(format!(
                    "expected {}, found {}",
                    layout.ty,
                    value.type_name()
                ));
            };
            let place = NativeInstancePlace::new(object)?;
            for (index, field) in fields.iter().enumerate() {
                let child = match place
                    .project(DynamicPathStep::Field(index))
                    .and_then(|p| p.take())
                {
                    Ok(v) => v,
                    Err(err) => {
                        for prev in fields[..index].iter().rev() {
                            unsafe {
                                raw_ops::drop_fully_initialized(
                                    dst.add(prev.offset as usize),
                                    prev.layout_id,
                                    layouts,
                                );
                            }
                        }
                        return Err(err);
                    }
                };
                if let Err(err) = unsafe {
                    value_to_slot_with_depth(
                        child,
                        dst.add(field.offset as usize),
                        field.layout_id,
                        linked,
                        default_ref_depth,
                    )
                } {
                    for prev in fields[..index].iter().rev() {
                        unsafe {
                            raw_ops::drop_fully_initialized(
                                dst.add(prev.offset as usize),
                                prev.layout_id,
                                layouts,
                            );
                        }
                    }
                    return Err(err);
                }
            }
            Ok(())
        }
        VmLayoutKind::Array {
            item,
            length,
            stride,
            ..
        } => {
            let Value::Dynamic(object) = value else {
                return Err(format!(
                    "expected {}, found {}",
                    layout.ty,
                    value.type_name()
                ));
            };
            let place = NativeInstancePlace::new(object)?;
            for index in 0..*length {
                let child = match place
                    .project(DynamicPathStep::Field(index))
                    .and_then(|p| p.take())
                {
                    Ok(v) => v,
                    Err(err) => {
                        for prev in (0..index).rev() {
                            unsafe {
                                raw_ops::drop_fully_initialized(
                                    dst.add(prev * (*stride as usize)),
                                    *item,
                                    layouts,
                                );
                            }
                        }
                        return Err(err);
                    }
                };
                if let Err(err) = unsafe {
                    value_to_slot_with_depth(
                        child,
                        dst.add(index * (*stride as usize)),
                        *item,
                        linked,
                        default_ref_depth,
                    )
                } {
                    for prev in (0..index).rev() {
                        unsafe {
                            raw_ops::drop_fully_initialized(
                                dst.add(prev * (*stride as usize)),
                                *item,
                                layouts,
                            );
                        }
                    }
                    return Err(err);
                }
            }
            Ok(())
        }
        VmLayoutKind::Option { item, item_offset } => {
            let taken = dynamic_option::take_owned_with_definitions(
                value,
                &linked.native_context.structs,
                &linked.native_context.enums,
            )?;
            match taken {
                None => {
                    unsafe { *dst = 0 };
                    Ok(())
                }
                Some(payload) => {
                    unsafe {
                        value_to_slot_with_depth(
                            payload,
                            dst.add(*item_offset as usize),
                            *item,
                            linked,
                            default_ref_depth,
                        )?;
                        *dst = 1;
                    }
                    Ok(())
                }
            }
        }
        VmLayoutKind::Result {
            ok,
            err,
            payload_offset,
        } => {
            let taken = dynamic_result::take_owned_with_definitions(
                value,
                &linked.native_context.structs,
                &linked.native_context.enums,
            )?;
            let off = *payload_offset as usize;
            match taken {
                Ok(payload) => {
                    unsafe {
                        value_to_slot_with_depth(
                            payload,
                            dst.add(off),
                            *ok,
                            linked,
                            default_ref_depth,
                        )?;
                        ptr::write(dst.cast::<u32>(), 0);
                    }
                    Ok(())
                }
                Err(payload) => {
                    unsafe {
                        value_to_slot_with_depth(
                            payload,
                            dst.add(off),
                            *err,
                            linked,
                            default_ref_depth,
                        )?;
                        ptr::write(dst.cast::<u32>(), 1);
                    }
                    Ok(())
                }
            }
        }
        VmLayoutKind::Variant {
            type_id,
            payload_offset,
            variants,
            ..
        } => {
            let tag = verify_enum_owner(&value, *type_id, linked)?;
            let Some(case) = variants.get(tag) else {
                return Err("enum variant index out of bounds".into());
            };
            let Value::Dynamic(object) = value else {
                return Err(format!(
                    "expected {}, found {}",
                    layout.ty,
                    value.type_name()
                ));
            };
            let payload_dst = unsafe { dst.add(*payload_offset as usize) };
            let payload_layout = layouts.get(case.payload_layout);
            match &payload_layout.kind {
                VmLayoutKind::Unit => {}
                VmLayoutKind::Tuple { fields, .. } => {
                    let place =
                        NativeInstancePlace::new(object)?.project(DynamicPathStep::Variant(tag))?;
                    for (index, field) in fields.iter().enumerate() {
                        let child = match place
                            .project(DynamicPathStep::Field(index))
                            .and_then(|p| p.take())
                        {
                            Ok(v) => v,
                            Err(err) => {
                                for prev in fields[..index].iter().rev() {
                                    unsafe {
                                        raw_ops::drop_fully_initialized(
                                            payload_dst.add(prev.offset as usize),
                                            prev.layout_id,
                                            layouts,
                                        );
                                    }
                                }
                                return Err(err);
                            }
                        };
                        if let Err(err) = unsafe {
                            value_to_slot_with_depth(
                                child,
                                payload_dst.add(field.offset as usize),
                                field.layout_id,
                                linked,
                                default_ref_depth,
                            )
                        } {
                            for prev in fields[..index].iter().rev() {
                                unsafe {
                                    raw_ops::drop_fully_initialized(
                                        payload_dst.add(prev.offset as usize),
                                        prev.layout_id,
                                        layouts,
                                    );
                                }
                            }
                            return Err(err);
                        }
                    }
                }
                _ => {
                    let place =
                        NativeInstancePlace::new(object)?.project(DynamicPathStep::Variant(tag))?;
                    let child = place.take()?;
                    unsafe {
                        value_to_slot_with_depth(
                            child,
                            payload_dst,
                            case.payload_layout,
                            linked,
                            default_ref_depth,
                        )?;
                    }
                }
            }
            unsafe { ptr::write(dst.cast::<u32>(), tag as u32) };
            Ok(())
        }
        VmLayoutKind::Str => Err("cannot store unsized str into slot".into()),
        VmLayoutKind::Slice { .. } => Err("cannot store unsized slice into slot".into()),
    }
}

fn read_integer_value(ptr: *const u8, kind: IntegerType) -> Value {
    match kind {
        IntegerType::I8 => Value::from(numeric::native_i8(unsafe { *ptr.cast::<i8>() })),
        IntegerType::I16 => Value::from(numeric::native_i16(unsafe { *ptr.cast::<i16>() })),
        IntegerType::I32 => Value::from(numeric::native_i32(unsafe { *ptr.cast::<i32>() })),
        IntegerType::I64 => Value::from(numeric::native_i64(unsafe { *ptr.cast::<i64>() })),
        IntegerType::I128 => Value::from(numeric::native_i128(unsafe { *ptr.cast::<i128>() })),
        IntegerType::Isize => Value::from(numeric::native_isize(unsafe { *ptr.cast::<isize>() })),
        IntegerType::U8 => Value::from(numeric::native_u8(unsafe { *ptr.cast::<u8>() })),
        IntegerType::U16 => Value::from(numeric::native_u16(unsafe { *ptr.cast::<u16>() })),
        IntegerType::U32 => Value::from(numeric::native_u32(unsafe { *ptr.cast::<u32>() })),
        IntegerType::U64 => Value::from(numeric::native_u64(unsafe { *ptr.cast::<u64>() })),
        IntegerType::U128 => Value::from(numeric::native_u128(unsafe { *ptr.cast::<u128>() })),
        IntegerType::Usize => Value::from(numeric::native_usize(unsafe { *ptr.cast::<usize>() })),
    }
}

unsafe fn write_integer_value(value: Value, dst: *mut u8, kind: IntegerType) -> Result<(), String> {
    macro_rules! write_int {
        ($ty:ty, $payload:ident) => {{
            let v = numeric::$payload(&value)
                .or_else(|| {
                    if Type::of_value(&value) != Some(Type::Integer(kind)) {
                        return None;
                    }
                    value.get_cloned::<$ty>().ok().or_else(|| match &value {
                        Value::Native(object) => object.with::<$ty, _>(|v| *v).ok(),
                        _ => None,
                    })
                })
                .ok_or_else(|| format!("expected {}, found {}", kind.name(), value.type_name()))?;
            unsafe { ptr::write(dst.cast::<$ty>(), v) };
            Ok(())
        }};
    }
    match kind {
        IntegerType::I8 => write_int!(i8, i8_payload),
        IntegerType::I16 => write_int!(i16, i16_payload),
        IntegerType::I32 => write_int!(i32, i32_payload),
        IntegerType::I64 => write_int!(i64, i64_payload),
        IntegerType::I128 => write_int!(i128, i128_payload),
        IntegerType::Isize => write_int!(isize, isize_payload),
        IntegerType::U8 => write_int!(u8, u8_payload),
        IntegerType::U16 => write_int!(u16, u16_payload),
        IntegerType::U32 => write_int!(u32, u32_payload),
        IntegerType::U64 => write_int!(u64, u64_payload),
        IntegerType::U128 => write_int!(u128, u128_payload),
        IntegerType::Usize => write_int!(usize, usize_payload),
    }
}

fn same_fields(left: &[NamedField], right: &[NamedField]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .all(|(a, b)| a.name == b.name && a.type_annotation == b.type_annotation)
}

fn same_variant(expected: &EnumVariant, actual: &EnumVariant) -> bool {
    use EnumVariant::*;
    match (expected, actual) {
        (Unit { name: a, .. }, Unit { name: b, .. }) => a == b,
        (
            Tuple {
                name: a,
                fields: left,
                ..
            },
            Tuple {
                name: b,
                fields: right,
                ..
            },
        ) => a == b && left == right,
        (
            Record {
                name: a,
                fields: left,
                ..
            },
            Record {
                name: b,
                fields: right,
                ..
            },
        ) => a == b && same_fields(left, right),
        _ => false,
    }
}

pub(in crate::image) fn struct_owner_matches(
    expected: &Rc<StructType>,
    actual: &Rc<StructType>,
) -> Result<bool, String> {
    if Rc::ptr_eq(expected, actual) {
        return Ok(true);
    }
    if expected.name != actual.name {
        return Ok(false);
    }
    if !same_fields(&expected.fields, &actual.fields) {
        return Err(format!(
            "value does not match the declaration of {} in the supplying image",
            expected.name
        ));
    }
    Ok(true)
}

pub(in crate::image) fn enum_owner_matches(
    expected: &Rc<EnumType>,
    actual: &NativeEnumVariant,
) -> Result<bool, String> {
    if Rc::ptr_eq(expected, &actual.definition) {
        return Ok(true);
    }
    if expected.name != actual.definition.name {
        return Ok(false);
    }
    let compatible = expected.host_definition == actual.definition.host_definition
        && expected
            .variants
            .get(actual.index)
            .is_some_and(|variant| same_variant(variant, actual.declaration()));
    if !compatible {
        return Err(format!(
            "value does not match the declaration of {} in the supplying image",
            expected.name
        ));
    }
    Ok(true)
}

fn verify_struct_owner(
    value: &Value,
    type_id: usize,
    linked: &LinkedBytecodeInner,
) -> Result<(), String> {
    let Some(RuntimeType::Struct(expected)) = linked.linked_types().get(type_id) else {
        return Err("invalid struct type id".into());
    };
    let source_codec = match value {
        Value::Dynamic(object) => object.descriptor().metadata::<NativeRecordCodec>(),
        _ => None,
    };
    let matched = with_raw_read(value, |read| {
        read.with_referent(|read, reference| {
            let Read::View(view) = read else {
                return Ok(false);
            };
            let target_codec;
            let codec = if let Some(reference) = reference {
                target_codec = reference.native_codec()?;
                target_codec.as_deref()
            } else {
                source_codec.as_deref()
            };
            let layout = view.layout()?;
            let Some(Declaration::StructType(actual)) =
                codec.and_then(|codec| codec.nominal_definition(layout.rils_type()))
            else {
                return Ok(false);
            };
            struct_owner_matches(expected, &actual)
        })?
    })??;
    if !matched {
        return Err(format!(
            "expected struct `{}`, found {}",
            expected.name,
            value.type_name()
        ));
    }
    Ok(())
}

fn verify_enum_owner(
    value: &Value,
    type_id: usize,
    linked: &LinkedBytecodeInner,
) -> Result<usize, String> {
    let Some(RuntimeType::Enum(expected)) = linked.linked_types().get(type_id) else {
        return Err("invalid enum type id".into());
    };
    let source_codec = match value {
        Value::Dynamic(object) => object.descriptor().metadata::<NativeRecordCodec>(),
        _ => None,
    };
    let index = with_raw_read(value, |read| {
        read.with_referent(|read, reference| -> Result<Option<usize>, String> {
            let Read::View(view) = read else {
                return Ok(None);
            };
            let target_codec;
            let codec = if let Some(reference) = reference {
                target_codec = reference.native_codec()?;
                target_codec.as_deref()
            } else {
                source_codec.as_deref()
            };
            let layout = view.layout()?;
            let Some(Declaration::EnumType(actual)) =
                codec.and_then(|codec| codec.nominal_definition(layout.rils_type()))
            else {
                return Ok(None);
            };
            let variant_index = view.variant_index()?;
            let active = NativeEnumVariant::new(actual, variant_index)?;
            if !enum_owner_matches(expected, &active)? {
                return Ok(None);
            }
            Ok(Some(variant_index))
        })?
    })??;
    index.ok_or_else(|| {
        format!(
            "expected enum `{}`, found {}",
            expected.name,
            value.type_name()
        )
    })
}
