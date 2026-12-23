//! Zero-`Value` raw slot operations driven by `LayoutTable` and static drop-flag bitmaps.

use std::{ptr, rc::Rc};

use rils_execution::value::{HostObject, Value};
use rils_native::LayoutId;

use super::{
    LayoutTable, VmLayoutKind, VmString,
    borrow::{VmCallable, VmRef, VmSliceRef, VmStrRef},
    containers::{RawCollectionCell, RawCollectionData, VmCollection, VmCollectionKind, VmCursor},
};

/// Reads bit `bit` from the drop-flag bitmap at `words`.
///
/// # Safety
/// `words` must point to at least `(bit / 64) + 1` initialized `u64` words.
#[inline(always)]
pub(in crate::image) unsafe fn bit_get(words: *const u64, bit: u16) -> bool {
    let word = unsafe { *words.add((bit >> 6) as usize) };
    (word & (1u64 << (bit & 63))) != 0
}

/// Sets bit `bit` in the drop-flag bitmap at `words`.
///
/// # Safety
/// `words` must point to at least `(bit / 64) + 1` writable `u64` words.
#[inline(always)]
pub(in crate::image) unsafe fn bit_set(words: *mut u64, bit: u16) {
    let slot = unsafe { &mut *words.add((bit >> 6) as usize) };
    *slot |= 1u64 << (bit & 63);
}

/// Clears bit `bit` in the drop-flag bitmap at `words`.
///
/// # Safety
/// `words` must point to at least `(bit / 64) + 1` writable `u64` words.
#[inline(always)]
pub(in crate::image) unsafe fn bit_clear(words: *mut u64, bit: u16) {
    let slot = unsafe { &mut *words.add((bit >> 6) as usize) };
    *slot &= !(1u64 << (bit & 63));
}

/// Returns `true` iff every bit in `[start, start + len)` is `1`.
///
/// # Safety
/// `words` must cover all bits in `[start, start + len)`.
#[inline]
pub(in crate::image) unsafe fn bits_all_set(words: *const u64, start: u16, len: u16) -> bool {
    if len == 0 {
        return true;
    }
    let word_idx = (start >> 6) as usize;
    let bit_off = start & 63;
    if u32::from(bit_off) + u32::from(len) <= 64 {
        let mask = if len == 64 {
            u64::MAX
        } else {
            ((1u64 << len) - 1) << bit_off
        };
        return (unsafe { *words.add(word_idx) } & mask) == mask;
    }
    for bit in start..start + len {
        if !unsafe { bit_get(words, bit) } {
            return false;
        }
    }
    true
}

/// Returns `true` iff at least one bit in `[start, start + len)` is `1`.
///
/// # Safety
/// `words` must cover all bits in `[start, start + len)`.
#[inline]
pub(in crate::image) unsafe fn bits_any_set(words: *const u64, start: u16, len: u16) -> bool {
    if len == 0 {
        return false;
    }
    let word_idx = (start >> 6) as usize;
    let bit_off = start & 63;
    if u32::from(bit_off) + u32::from(len) <= 64 {
        let mask = if len == 64 {
            u64::MAX
        } else {
            ((1u64 << len) - 1) << bit_off
        };
        return (unsafe { *words.add(word_idx) } & mask) != 0;
    }
    for bit in start..start + len {
        if unsafe { bit_get(words, bit) } {
            return true;
        }
    }
    false
}

/// Sets every bit in `[start, start + len)` to `1`.
///
/// # Safety
/// `words` must cover all bits in `[start, start + len)`.
#[inline]
pub(in crate::image) unsafe fn bits_set_range(words: *mut u64, start: u16, len: u16) {
    if len == 0 {
        return;
    }
    let word_idx = (start >> 6) as usize;
    let bit_off = start & 63;
    if u32::from(bit_off) + u32::from(len) <= 64 {
        let mask = if len == 64 {
            u64::MAX
        } else {
            ((1u64 << len) - 1) << bit_off
        };
        unsafe { *words.add(word_idx) |= mask };
        return;
    }
    for bit in start..start + len {
        unsafe { bit_set(words, bit) };
    }
}

/// Clears every bit in `[start, start + len)` to `0`.
///
/// # Safety
/// `words` must cover all bits in `[start, start + len)`.
#[inline]
pub(in crate::image) unsafe fn bits_clear_range(words: *mut u64, start: u16, len: u16) {
    if len == 0 {
        return;
    }
    let word_idx = (start >> 6) as usize;
    let bit_off = start & 63;
    if u32::from(bit_off) + u32::from(len) <= 64 {
        let mask = if len == 64 {
            u64::MAX
        } else {
            ((1u64 << len) - 1) << bit_off
        };
        unsafe { *words.add(word_idx) &= !mask };
        return;
    }
    for bit in start..start + len {
        unsafe { bit_clear(words, bit) };
    }
}

/// Drops any initialized value/fields at `ptr` according to the bitmap at `flags[bit_start..]`.
///
/// Always clears each drop bit BEFORE invoking the destructor to prevent double drops on unwind.
///
/// # Safety
/// `ptr` must be properly aligned for `layout_id`, and `flags[bit_start..]` must accurately
/// describe which leaves/fields at `ptr` are currently initialized.
pub(in crate::image) unsafe fn drop_in_place(
    ptr: *mut u8,
    layout_id: LayoutId,
    flags: *mut u64,
    bit_start: u16,
    layouts: &LayoutTable,
) {
    let layout = layouts.get(layout_id);
    if layout.drop_bits == 0 {
        return;
    }
    if !unsafe { bits_any_set(flags, bit_start, layout.drop_bits) } {
        return;
    }
    match &layout.kind {
        VmLayoutKind::Unit
        | VmLayoutKind::Bool
        | VmLayoutKind::Integer(_)
        | VmLayoutKind::Float(_)
        | VmLayoutKind::Char
        | VmLayoutKind::Str
        | VmLayoutKind::Slice { .. } => {}
        VmLayoutKind::String => {
            if unsafe { bit_get(flags, bit_start) } {
                unsafe {
                    bit_clear(flags, bit_start);
                    ptr::drop_in_place(ptr.cast::<VmString>());
                }
            }
        }
        VmLayoutKind::StrRef => {
            if unsafe { bit_get(flags, bit_start) } {
                unsafe {
                    bit_clear(flags, bit_start);
                    (*ptr.cast::<VmStrRef>()).drop_ref();
                }
            }
        }
        VmLayoutKind::SliceRef { .. } => {
            if unsafe { bit_get(flags, bit_start) } {
                unsafe {
                    bit_clear(flags, bit_start);
                    (*ptr.cast::<VmSliceRef>()).drop_ref();
                }
            }
        }
        VmLayoutKind::VmRef { .. } => {
            if unsafe { bit_get(flags, bit_start) } {
                unsafe {
                    bit_clear(flags, bit_start);
                    (*ptr.cast::<VmRef>()).drop_ref();
                }
            }
        }
        VmLayoutKind::Callable => {
            if unsafe { bit_get(flags, bit_start) } {
                unsafe {
                    bit_clear(flags, bit_start);
                    ptr::drop_in_place(ptr.cast::<VmCallable>());
                }
            }
        }
        VmLayoutKind::Host { .. } => {
            if unsafe { bit_get(flags, bit_start) } {
                unsafe {
                    bit_clear(flags, bit_start);
                    ptr::drop_in_place(ptr.cast::<Rc<HostObject>>());
                }
            }
        }
        VmLayoutKind::Sequence { .. } | VmLayoutKind::RustLeaf | VmLayoutKind::Opaque => {
            if unsafe { bit_get(flags, bit_start) } {
                unsafe {
                    bit_clear(flags, bit_start);
                    ptr::drop_in_place(ptr.cast::<Value>());
                }
            }
        }
        VmLayoutKind::VmCollection { .. } => {
            if unsafe { bit_get(flags, bit_start) } {
                unsafe {
                    bit_clear(flags, bit_start);
                    ptr::drop_in_place(ptr.cast::<VmCollection>());
                }
            }
        }
        VmLayoutKind::VmCursor { .. } => {
            if unsafe { bit_get(flags, bit_start) } {
                unsafe {
                    bit_clear(flags, bit_start);
                    ptr::drop_in_place(ptr.cast::<VmCursor>());
                }
            }
        }
        VmLayoutKind::Tuple {
            fields,
            has_header_bit,
        }
        | VmLayoutKind::Record {
            fields,
            has_header_bit,
            ..
        } => {
            if *has_header_bit {
                unsafe { bit_clear(flags, bit_start) };
            }
            for field in fields.iter().rev() {
                if layouts.get(field.layout_id).drop_bits > 0 {
                    unsafe {
                        drop_in_place(
                            ptr.add(field.offset as usize),
                            field.layout_id,
                            flags,
                            bit_start + field.drop_bit_offset,
                            layouts,
                        );
                    }
                }
            }
        }
        VmLayoutKind::Array {
            item,
            length,
            stride,
            ..
        } => {
            if *length <= 64 {
                for index in (0..*length).rev() {
                    let bit = bit_start + index as u16;
                    if unsafe { bit_get(flags, bit) } {
                        unsafe {
                            bit_clear(flags, bit);
                            drop_fully_initialized(
                                ptr.add(index * (*stride as usize)),
                                *item,
                                layouts,
                            );
                        }
                    }
                }
            } else if unsafe { bit_get(flags, bit_start) } {
                unsafe { bit_clear(flags, bit_start) };
                for index in (0..*length).rev() {
                    unsafe {
                        drop_fully_initialized(ptr.add(index * (*stride as usize)), *item, layouts);
                    }
                }
            }
        }
        VmLayoutKind::Option { item, item_offset } => {
            if unsafe { bit_get(flags, bit_start) } {
                unsafe { bit_clear(flags, bit_start) };
                let tag = unsafe { *ptr };
                if tag == 1 {
                    unsafe {
                        drop_fully_initialized(ptr.add(*item_offset as usize), *item, layouts);
                    }
                }
            }
        }
        VmLayoutKind::Result {
            ok,
            err,
            payload_offset,
        } => {
            if unsafe { bit_get(flags, bit_start) } {
                unsafe { bit_clear(flags, bit_start) };
                let tag = unsafe { *ptr.cast::<u32>() };
                let payload = unsafe { ptr.add(*payload_offset as usize) };
                match tag {
                    0 => unsafe { drop_fully_initialized(payload, *ok, layouts) },
                    1 => unsafe { drop_fully_initialized(payload, *err, layouts) },
                    _ => {}
                }
            }
        }
        VmLayoutKind::Variant {
            payload_offset,
            variants,
            ..
        } => {
            if unsafe { bit_get(flags, bit_start) } {
                unsafe { bit_clear(flags, bit_start) };
                let tag = unsafe { *ptr.cast::<u32>() };
                if let Some(case) = variants.get(tag as usize) {
                    let payload = unsafe { ptr.add(*payload_offset as usize) };
                    unsafe {
                        drop_in_place(payload, case.payload_layout, flags, bit_start + 1, layouts);
                    }
                }
            }
            unsafe { bits_clear_range(flags, bit_start, layout.drop_bits) };
        }
    }
}

/// Drops a guaranteed fully-initialized value at `ptr` in reverse field/element order.
///
/// # Safety
/// `ptr` must point to a fully initialized, properly aligned value of `layout_id`.
pub(in crate::image) unsafe fn drop_fully_initialized(
    ptr: *mut u8,
    layout_id: LayoutId,
    layouts: &LayoutTable,
) {
    let layout = layouts.get(layout_id);
    if !layout.needs_drop() {
        return;
    }
    match &layout.kind {
        VmLayoutKind::Unit
        | VmLayoutKind::Bool
        | VmLayoutKind::Integer(_)
        | VmLayoutKind::Float(_)
        | VmLayoutKind::Char
        | VmLayoutKind::Str
        | VmLayoutKind::Slice { .. } => {}
        VmLayoutKind::String => unsafe { ptr::drop_in_place(ptr.cast::<VmString>()) },
        VmLayoutKind::StrRef => unsafe { (*ptr.cast::<VmStrRef>()).drop_ref() },
        VmLayoutKind::SliceRef { .. } => unsafe { (*ptr.cast::<VmSliceRef>()).drop_ref() },
        VmLayoutKind::VmRef { .. } => unsafe { (*ptr.cast::<VmRef>()).drop_ref() },
        VmLayoutKind::Callable => unsafe { ptr::drop_in_place(ptr.cast::<VmCallable>()) },
        VmLayoutKind::Host { .. } => unsafe { ptr::drop_in_place(ptr.cast::<Rc<HostObject>>()) },
        VmLayoutKind::Sequence { .. } | VmLayoutKind::RustLeaf | VmLayoutKind::Opaque => unsafe {
            ptr::drop_in_place(ptr.cast::<Value>());
        },
        VmLayoutKind::VmCollection { .. } => unsafe {
            ptr::drop_in_place(ptr.cast::<VmCollection>());
        },
        VmLayoutKind::VmCursor { .. } => unsafe {
            ptr::drop_in_place(ptr.cast::<VmCursor>());
        },
        VmLayoutKind::Tuple { fields, .. } | VmLayoutKind::Record { fields, .. } => {
            for field in fields.iter().rev() {
                unsafe {
                    drop_fully_initialized(
                        ptr.add(field.offset as usize),
                        field.layout_id,
                        layouts,
                    );
                }
            }
        }
        VmLayoutKind::Array {
            item,
            length,
            stride,
            ..
        } => {
            for index in (0..*length).rev() {
                unsafe {
                    drop_fully_initialized(ptr.add(index * (*stride as usize)), *item, layouts);
                }
            }
        }
        VmLayoutKind::Option { item, item_offset } => {
            if unsafe { *ptr } == 1 {
                unsafe {
                    drop_fully_initialized(ptr.add(*item_offset as usize), *item, layouts);
                }
            }
        }
        VmLayoutKind::Result {
            ok,
            err,
            payload_offset,
        } => {
            let tag = unsafe { *ptr.cast::<u32>() };
            let payload = unsafe { ptr.add(*payload_offset as usize) };
            match tag {
                0 => unsafe { drop_fully_initialized(payload, *ok, layouts) },
                1 => unsafe { drop_fully_initialized(payload, *err, layouts) },
                _ => {}
            }
        }
        VmLayoutKind::Variant {
            payload_offset,
            variants,
            ..
        } => {
            let tag = unsafe { *ptr.cast::<u32>() };
            if let Some(case) = variants.get(tag as usize) {
                let payload = unsafe { ptr.add(*payload_offset as usize) };
                unsafe { drop_fully_initialized(payload, case.payload_layout, layouts) };
            }
        }
    }
}

/// Checks whether the concrete initialized value at `src` is Copy at runtime.
///
/// Most types are resolved statically via `layout.is_copy()`; `Callable` depends on
/// whether a bound receiver is Copy and whether its capability is repeatable.
///
/// # Safety
/// `src` must point to a fully initialized value of `layout_id`.
pub(in crate::image) unsafe fn is_runtime_copy(
    src: *const u8,
    layout_id: LayoutId,
    layouts: &LayoutTable,
) -> bool {
    let layout = layouts.get(layout_id);
    if layout.is_copy() {
        return true;
    }
    match &layout.kind {
        VmLayoutKind::Callable => unsafe { (*src.cast::<VmCallable>()).is_copy() },
        VmLayoutKind::Tuple { fields, .. } => fields
            .iter()
            .all(|f| unsafe { is_runtime_copy(src.add(f.offset as usize), f.layout_id, layouts) }),
        VmLayoutKind::Array {
            item,
            length,
            stride,
            ..
        } => {
            *length == 0
                || (0..*length).all(|i| unsafe {
                    is_runtime_copy(src.add(i * (*stride as usize)), *item, layouts)
                })
        }
        VmLayoutKind::Option { item, item_offset } => {
            if unsafe { *src } == 1 {
                unsafe { is_runtime_copy(src.add(*item_offset as usize), *item, layouts) }
            } else {
                true
            }
        }
        VmLayoutKind::Result {
            ok,
            err,
            payload_offset,
        } => match unsafe { *src.cast::<u32>() } {
            0 => unsafe { is_runtime_copy(src.add(*payload_offset as usize), *ok, layouts) },
            1 => unsafe { is_runtime_copy(src.add(*payload_offset as usize), *err, layouts) },
            _ => false,
        },
        _ => false,
    }
}

/// Copies a fully-initialized Copy value from `src` into uninitialized `dst`.
///
/// # Safety
/// `src` must hold a fully initialized value of `layout_id`; `dst` must point to properly
/// aligned uninitialized storage of at least `layout.size` bytes, non-overlapping with `src`.
pub(in crate::image) unsafe fn copy_in_place(
    src: *const u8,
    dst: *mut u8,
    layout_id: LayoutId,
    layouts: &LayoutTable,
) -> Result<(), &'static str> {
    let layout = layouts.get(layout_id);
    if layout.is_bitwise_copy() {
        if layout.size > 0 {
            unsafe { ptr::copy_nonoverlapping(src, dst, layout.size as usize) };
        }
        return Ok(());
    }
    match &layout.kind {
        VmLayoutKind::StrRef => {
            let cloned = unsafe { (*src.cast::<VmStrRef>()).clone_ref()? };
            unsafe { ptr::write(dst.cast::<VmStrRef>(), cloned) };
            Ok(())
        }
        VmLayoutKind::SliceRef { mutable, .. } => {
            if *mutable {
                return Err("cannot copy a mutable reference");
            }
            let cloned = unsafe { (*src.cast::<VmSliceRef>()).clone_ref()? };
            unsafe { ptr::write(dst.cast::<VmSliceRef>(), cloned) };
            Ok(())
        }
        VmLayoutKind::VmRef { mutable, .. } => {
            if *mutable {
                return Err("cannot copy a mutable reference");
            }
            let cloned = unsafe { (*src.cast::<VmRef>()).clone_ref()? };
            unsafe { ptr::write(dst.cast::<VmRef>(), cloned) };
            Ok(())
        }
        VmLayoutKind::Callable => {
            let callable = unsafe { &*src.cast::<VmCallable>() };
            if !callable.is_copy() {
                return Err("cannot copy a non-Copy callable");
            }
            unsafe { ptr::write(dst.cast::<VmCallable>(), callable.clone()) };
            Ok(())
        }
        VmLayoutKind::Host { .. } => {
            if !layout.is_copy() {
                return Err("cannot copy a non-Copy host object");
            }
            let host = unsafe { &*src.cast::<Rc<HostObject>>() };
            unsafe { ptr::write(dst.cast::<Rc<HostObject>>(), Rc::clone(host)) };
            Ok(())
        }
        VmLayoutKind::Sequence { .. } | VmLayoutKind::RustLeaf | VmLayoutKind::Opaque => {
            let value = unsafe { &*src.cast::<Value>() };
            if !value.is_copy() {
                return Err("cannot copy a non-Copy value");
            }
            let cloned = value
                .clone_owned()
                .map_err(|_| "cannot copy a non-Copy value")?;
            unsafe { ptr::write(dst.cast::<Value>(), cloned) };
            Ok(())
        }
        VmLayoutKind::Tuple { fields, .. } | VmLayoutKind::Record { fields, .. } => {
            if matches!(layout.kind, VmLayoutKind::Record { .. }) && !layout.is_copy() {
                return Err("cannot copy a non-Copy struct");
            }
            for (index, field) in fields.iter().enumerate() {
                if let Err(err) = unsafe {
                    copy_in_place(
                        src.add(field.offset as usize),
                        dst.add(field.offset as usize),
                        field.layout_id,
                        layouts,
                    )
                } {
                    for prev in fields[..index].iter().rev() {
                        unsafe {
                            drop_fully_initialized(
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
            for index in 0..*length {
                let offset = index * (*stride as usize);
                if let Err(err) =
                    unsafe { copy_in_place(src.add(offset), dst.add(offset), *item, layouts) }
                {
                    for prev in (0..index).rev() {
                        unsafe {
                            drop_fully_initialized(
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
            let tag = unsafe { *src };
            unsafe { *dst = tag };
            if tag == 1 {
                unsafe {
                    copy_in_place(
                        src.add(*item_offset as usize),
                        dst.add(*item_offset as usize),
                        *item,
                        layouts,
                    )?;
                }
            }
            Ok(())
        }
        VmLayoutKind::Result {
            ok,
            err,
            payload_offset,
        } => {
            let tag = unsafe { *src.cast::<u32>() };
            unsafe { ptr::write(dst.cast::<u32>(), tag) };
            let off = *payload_offset as usize;
            match tag {
                0 => unsafe { copy_in_place(src.add(off), dst.add(off), *ok, layouts) },
                1 => unsafe { copy_in_place(src.add(off), dst.add(off), *err, layouts) },
                _ => Err("invalid Result discriminant"),
            }
        }
        VmLayoutKind::Variant {
            payload_offset,
            variants,
            ..
        } => {
            if !layout.is_copy() {
                return Err("cannot copy a non-Copy enum");
            }
            let tag = unsafe { *src.cast::<u32>() };
            let Some(case) = variants.get(tag as usize) else {
                return Err("invalid enum discriminant");
            };
            unsafe { ptr::write(dst.cast::<u32>(), tag) };
            let off = *payload_offset as usize;
            unsafe { copy_in_place(src.add(off), dst.add(off), case.payload_layout, layouts) }
        }
        VmLayoutKind::String => Err("cannot copy a non-Copy string"),
        _ => Err("cannot copy value"),
    }
}

/// Deep-clones a fully-initialized constant value (including non-Copy `String` / aggregates)
/// from `src` into uninitialized `dst`. Used when reading `const` module slots.
///
/// # Safety
/// `src` must hold a fully initialized value of `layout_id`; `dst` must point to properly
/// aligned uninitialized storage of at least `layout.size` bytes, non-overlapping with `src`.
pub(in crate::image) unsafe fn clone_constant_in_place(
    src: *const u8,
    dst: *mut u8,
    layout_id: LayoutId,
    layouts: &LayoutTable,
) -> Result<(), &'static str> {
    let layout = layouts.get(layout_id);
    if layout.is_bitwise_copy() {
        if layout.size > 0 {
            unsafe { ptr::copy_nonoverlapping(src, dst, layout.size as usize) };
        }
        return Ok(());
    }
    match &layout.kind {
        VmLayoutKind::String => {
            let s = unsafe { (*src.cast::<VmString>()).clone() };
            unsafe { ptr::write(dst.cast::<VmString>(), s) };
            Ok(())
        }
        VmLayoutKind::StrRef => {
            let cloned = unsafe { (*src.cast::<VmStrRef>()).clone_ref()? };
            unsafe { ptr::write(dst.cast::<VmStrRef>(), cloned) };
            Ok(())
        }
        VmLayoutKind::SliceRef { mutable, .. } => {
            if *mutable {
                return Err("cannot copy a mutable reference");
            }
            let cloned = unsafe { (*src.cast::<VmSliceRef>()).clone_ref()? };
            unsafe { ptr::write(dst.cast::<VmSliceRef>(), cloned) };
            Ok(())
        }
        VmLayoutKind::VmRef { mutable, .. } => {
            if *mutable {
                return Err("cannot copy a mutable reference");
            }
            let cloned = unsafe { (*src.cast::<VmRef>()).clone_ref()? };
            unsafe { ptr::write(dst.cast::<VmRef>(), cloned) };
            Ok(())
        }
        VmLayoutKind::Callable => {
            let callable = unsafe { (*src.cast::<VmCallable>()).clone() };
            unsafe { ptr::write(dst.cast::<VmCallable>(), callable) };
            Ok(())
        }
        VmLayoutKind::Host { .. } => {
            let host = unsafe { Rc::clone(&*src.cast::<Rc<HostObject>>()) };
            unsafe { ptr::write(dst.cast::<Rc<HostObject>>(), host) };
            Ok(())
        }
        VmLayoutKind::Sequence { .. } | VmLayoutKind::RustLeaf | VmLayoutKind::Opaque => {
            let cloned = unsafe { (*src.cast::<Value>()).clone_owned() }
                .map_err(|_| "cannot duplicate constant value")?;
            unsafe { ptr::write(dst.cast::<Value>(), cloned) };
            Ok(())
        }
        VmLayoutKind::VmCollection {
            kind, entry_layout, ..
        } => {
            let src_col = unsafe { &*src.cast::<VmCollection>() };
            let src_cell = src_col.cell();
            let entry_id = entry_layout.unwrap_or_else(|| layouts.opaque_value_layout());
            let mut new_data = RawCollectionData::new_empty(*kind, entry_id, layouts);
            let elem_size = layouts.get(entry_id).size as usize;
            let mut tmp_stack = [0u128; 8];
            let mut tmp_heap = Vec::new();
            let tmp_ptr = if elem_size <= std::mem::size_of_val(&tmp_stack) {
                tmp_stack.as_mut_ptr().cast::<u8>()
            } else {
                tmp_heap.resize(elem_size.div_ceil(16), 0u128);
                tmp_heap.as_mut_ptr().cast::<u8>()
            };
            let src_data = unsafe { &*src_cell.data.get() };
            let clone_res: Result<(), &'static str> = unsafe {
                src_data.for_each_entry_ptr(|entry_ptr| {
                    clone_constant_in_place(entry_ptr, tmp_ptr, entry_id, layouts)?;
                    match &mut new_data {
                        RawCollectionData::Vec(b) | RawCollectionData::Heap(b) => {
                            b.push_raw(tmp_ptr);
                        }
                        RawCollectionData::Deque(d) => d.push_back_raw(tmp_ptr),
                        RawCollectionData::HashMap(t) | RawCollectionData::HashSet(t) => {
                            t.entries.push_raw(tmp_ptr);
                            t.indexed = false;
                        }
                        RawCollectionData::BTreeMap(o) | RawCollectionData::BTreeSet(o) => {
                            o.push_sorted_back(tmp_ptr, layouts);
                        }
                    }
                    Ok(())
                })
            };
            if let Err(err) = clone_res {
                match &mut new_data {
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
            let _ = VmCollectionKind::Vec;
            let cloned = VmCollection(RawCollectionCell::new(
                new_data,
                Rc::clone(&src_cell.layouts),
            ));
            unsafe { ptr::write(dst.cast::<VmCollection>(), cloned) };
            Ok(())
        }
        VmLayoutKind::Tuple { fields, .. } | VmLayoutKind::Record { fields, .. } => {
            for (index, field) in fields.iter().enumerate() {
                if let Err(err) = unsafe {
                    clone_constant_in_place(
                        src.add(field.offset as usize),
                        dst.add(field.offset as usize),
                        field.layout_id,
                        layouts,
                    )
                } {
                    for prev in fields[..index].iter().rev() {
                        unsafe {
                            drop_fully_initialized(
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
            for index in 0..*length {
                let offset = index * (*stride as usize);
                if let Err(err) = unsafe {
                    clone_constant_in_place(src.add(offset), dst.add(offset), *item, layouts)
                } {
                    for prev in (0..index).rev() {
                        unsafe {
                            drop_fully_initialized(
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
            let tag = unsafe { *src };
            unsafe { *dst = tag };
            if tag == 1 {
                unsafe {
                    clone_constant_in_place(
                        src.add(*item_offset as usize),
                        dst.add(*item_offset as usize),
                        *item,
                        layouts,
                    )?;
                }
            }
            Ok(())
        }
        VmLayoutKind::Result {
            ok,
            err,
            payload_offset,
        } => {
            let tag = unsafe { *src.cast::<u32>() };
            unsafe { ptr::write(dst.cast::<u32>(), tag) };
            let off = *payload_offset as usize;
            match tag {
                0 => unsafe { clone_constant_in_place(src.add(off), dst.add(off), *ok, layouts) },
                1 => unsafe { clone_constant_in_place(src.add(off), dst.add(off), *err, layouts) },
                _ => Err("invalid Result discriminant"),
            }
        }
        VmLayoutKind::Variant {
            payload_offset,
            variants,
            ..
        } => {
            let tag = unsafe { *src.cast::<u32>() };
            let Some(case) = variants.get(tag as usize) else {
                return Err("invalid enum discriminant");
            };
            unsafe { ptr::write(dst.cast::<u32>(), tag) };
            let off = *payload_offset as usize;
            unsafe {
                clone_constant_in_place(src.add(off), dst.add(off), case.payload_layout, layouts)
            }
        }
        _ => Err("cannot duplicate constant value"),
    }
}

/// Validates that no active `VmRef` inside `ptr` has a `frame_depth > max_allowed_depth`.
///
/// Skips all non-reference layouts in a single flag bit test.
///
/// # Safety
/// `ptr` must hold a fully initialized value of `layout_id`.
pub(in crate::image) unsafe fn check_no_ref_escape(
    ptr: *const u8,
    layout_id: LayoutId,
    max_allowed_depth: u16,
    layouts: &LayoutTable,
) -> Result<(), &'static str> {
    let layout = layouts.get(layout_id);
    if !layout.contains_refs() {
        return Ok(());
    }
    match &layout.kind {
        VmLayoutKind::StrRef => {
            let depth = unsafe { (*ptr.cast::<VmStrRef>()).frame_depth() };
            if depth != super::borrow::BorrowHeader::STATIC_DEPTH && depth > max_allowed_depth {
                return Err("reference cannot escape its lexical scope");
            }
            Ok(())
        }
        VmLayoutKind::SliceRef { .. } => {
            let depth = unsafe { (*ptr.cast::<VmSliceRef>()).frame_depth() };
            if depth != super::borrow::BorrowHeader::STATIC_DEPTH && depth > max_allowed_depth {
                return Err("reference cannot escape its lexical scope");
            }
            Ok(())
        }
        VmLayoutKind::VmRef { .. } => {
            let depth = unsafe { (*ptr.cast::<VmRef>()).frame_depth() };
            // `STATIC_DEPTH` (u16::MAX) represents global/module storage which never escapes.
            if depth != super::borrow::BorrowHeader::STATIC_DEPTH && depth > max_allowed_depth {
                return Err("reference cannot escape its lexical scope");
            }
            Ok(())
        }
        VmLayoutKind::Tuple { fields, .. } | VmLayoutKind::Record { fields, .. } => {
            for field in fields {
                if layouts.get(field.layout_id).contains_refs() {
                    unsafe {
                        check_no_ref_escape(
                            ptr.add(field.offset as usize),
                            field.layout_id,
                            max_allowed_depth,
                            layouts,
                        )?;
                    }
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
            if layouts.get(*item).contains_refs() {
                for index in 0..*length {
                    unsafe {
                        check_no_ref_escape(
                            ptr.add(index * (*stride as usize)),
                            *item,
                            max_allowed_depth,
                            layouts,
                        )?;
                    }
                }
            }
            Ok(())
        }
        VmLayoutKind::Option { item, item_offset } => {
            if unsafe { *ptr } == 1 {
                unsafe {
                    check_no_ref_escape(
                        ptr.add(*item_offset as usize),
                        *item,
                        max_allowed_depth,
                        layouts,
                    )?;
                }
            }
            Ok(())
        }
        VmLayoutKind::Result {
            ok,
            err,
            payload_offset,
        } => {
            let tag = unsafe { *ptr.cast::<u32>() };
            let off = *payload_offset as usize;
            match tag {
                0 => unsafe { check_no_ref_escape(ptr.add(off), *ok, max_allowed_depth, layouts) },
                1 => unsafe { check_no_ref_escape(ptr.add(off), *err, max_allowed_depth, layouts) },
                _ => Ok(()),
            }
        }
        VmLayoutKind::Variant {
            payload_offset,
            variants,
            ..
        } => {
            let tag = unsafe { *ptr.cast::<u32>() };
            if let Some(case) = variants.get(tag as usize) {
                unsafe {
                    check_no_ref_escape(
                        ptr.add(*payload_offset as usize),
                        case.payload_layout,
                        max_allowed_depth,
                        layouts,
                    )?;
                }
            }
            Ok(())
        }
        VmLayoutKind::Callable => {
            let callable = unsafe { &*ptr.cast::<VmCallable>() };
            if let Some(bound) = &callable.0.bound_receiver {
                unsafe {
                    check_no_ref_escape(
                        bound.data.as_ptr(),
                        bound.layout_id,
                        max_allowed_depth,
                        layouts,
                    )?;
                }
            }
            Ok(())
        }
        VmLayoutKind::Sequence { .. } | VmLayoutKind::RustLeaf | VmLayoutKind::Opaque => {
            let value = unsafe { &*ptr.cast::<Value>() };
            check_value_ref_escape(value, max_allowed_depth)
        }
        VmLayoutKind::VmCollection { entry_layout, .. } => {
            let Some(entry_id) = *entry_layout else {
                return Ok(());
            };
            if !layouts.get(entry_id).contains_refs() {
                return Ok(());
            }
            let col = unsafe { &*ptr.cast::<VmCollection>() };
            let data = unsafe { &*col.cell().data.get() };
            unsafe {
                data.for_each_entry_ptr(|entry_ptr| {
                    check_no_ref_escape(entry_ptr, entry_id, max_allowed_depth, layouts)
                })
            }
        }
        VmLayoutKind::VmCursor { .. } => {
            let cursor = unsafe { &*ptr.cast::<VmCursor>() };
            cursor.check_ref_escape(max_allowed_depth, layouts)
        }
        _ => Ok(()),
    }
}

pub(in crate::image) fn check_value_ref_escape_pub(
    value: &Value,
    max_allowed_depth: u16,
) -> Result<(), &'static str> {
    check_value_ref_escape(value, max_allowed_depth)
}

fn check_value_ref_escape(value: &Value, max_allowed_depth: u16) -> Result<(), &'static str> {
    if !value.contains_reference() {
        return Ok(());
    }
    if let Some(reference) = value.as_reference() {
        if let Some(depth) = reference.external_frame_depth()
            && depth != super::borrow::BorrowHeader::STATIC_DEPTH
            && depth > max_allowed_depth
        {
            return Err("reference cannot escape its lexical scope");
        }
        return Ok(());
    }
    // Check nested dynamic container elements/fields for external VM references.
    if let Value::Dynamic(object) = value {
        let mut escaped = false;
        let _ = object.with(|dynamic| {
            let _ = visit_dynamic_refs(dynamic.view(), max_allowed_depth, &mut escaped);
        });
        if escaped {
            return Err("reference cannot escape its lexical scope");
        }
    }
    Ok(())
}

fn visit_dynamic_refs(
    view: rils_value::DynamicValueRef<'_>,
    max_allowed_depth: u16,
    escaped: &mut bool,
) -> Result<(), String> {
    if *escaped {
        return Ok(());
    }
    let layout = view.layout()?;
    if layout.is_rust_type::<Rc<rils_execution::value::ReferenceValue>>() {
        view.with_rust::<Rc<rils_execution::value::ReferenceValue>, _>(|reference| {
            if let Some(depth) = reference.external_frame_depth()
                && depth != super::borrow::BorrowHeader::STATIC_DEPTH
                && depth > max_allowed_depth
            {
                *escaped = true;
            }
        })?;
        return Ok(());
    }
    if layout.is_sequence() {
        let len = view.sequence_len()?;
        for index in 0..len {
            view.with_sequence_item(index, |item| {
                visit_dynamic_refs(item, max_allowed_depth, escaped)
            })??;
            if *escaped {
                break;
            }
        }
        return Ok(());
    }
    if layout.option_item().is_some() {
        if view.option_is_some()? {
            visit_dynamic_refs(view.option_item()?, max_allowed_depth, escaped)?;
        }
        return Ok(());
    }
    if layout.variant_alternatives().is_some() {
        visit_dynamic_refs(view.variant_payload()?, max_allowed_depth, escaped)?;
        return Ok(());
    }
    if let Some(count) = layout.field_count() {
        for index in 0..count {
            if let Ok(field) = view.field(index) {
                visit_dynamic_refs(field, max_allowed_depth, escaped)?;
                if *escaped {
                    break;
                }
            }
        }
    }
    Ok(())
}

/// Returns `true` iff any active `VmRef` inside `ptr` is mutable (`&mut T`).
///
/// Used when reading a Copy value through a shared `&T` reference to enforce Rils's
/// rule that shared references cannot extract mutable references.
///
/// # Safety
/// `ptr` must hold a fully initialized value of `layout_id`.
pub(in crate::image) unsafe fn contains_mutable_ref(
    ptr: *const u8,
    layout_id: LayoutId,
    layouts: &LayoutTable,
) -> bool {
    let layout = layouts.get(layout_id);
    if !layout.contains_refs() {
        return false;
    }
    match &layout.kind {
        VmLayoutKind::StrRef => false,
        VmLayoutKind::SliceRef { .. } => unsafe { (*ptr.cast::<VmSliceRef>()).is_mutable() },
        VmLayoutKind::VmRef { .. } => unsafe { (*ptr.cast::<VmRef>()).is_mutable() },
        VmLayoutKind::Tuple { fields, .. } | VmLayoutKind::Record { fields, .. } => {
            fields.iter().any(|field| {
                layouts.get(field.layout_id).contains_refs()
                    && unsafe {
                        contains_mutable_ref(
                            ptr.add(field.offset as usize),
                            field.layout_id,
                            layouts,
                        )
                    }
            })
        }
        VmLayoutKind::Array {
            item,
            length,
            stride,
            ..
        } => {
            layouts.get(*item).contains_refs()
                && (0..*length).any(|index| unsafe {
                    contains_mutable_ref(ptr.add(index * (*stride as usize)), *item, layouts)
                })
        }
        VmLayoutKind::Option { item, item_offset } => {
            (unsafe { *ptr }) == 1
                && unsafe { contains_mutable_ref(ptr.add(*item_offset as usize), *item, layouts) }
        }
        VmLayoutKind::Result {
            ok,
            err,
            payload_offset,
        } => {
            let off = *payload_offset as usize;
            match unsafe { *ptr.cast::<u32>() } {
                0 => unsafe { contains_mutable_ref(ptr.add(off), *ok, layouts) },
                1 => unsafe { contains_mutable_ref(ptr.add(off), *err, layouts) },
                _ => false,
            }
        }
        VmLayoutKind::Variant {
            payload_offset,
            variants,
            ..
        } => {
            let tag = unsafe { *ptr.cast::<u32>() };
            variants.get(tag as usize).is_some_and(|case| unsafe {
                contains_mutable_ref(
                    ptr.add(*payload_offset as usize),
                    case.payload_layout,
                    layouts,
                )
            })
        }
        VmLayoutKind::Callable => {
            let callable = unsafe { &*ptr.cast::<VmCallable>() };
            callable
                .0
                .bound_receiver
                .as_ref()
                .is_some_and(|bound| unsafe {
                    contains_mutable_ref(bound.data.as_ptr(), bound.layout_id, layouts)
                })
        }
        VmLayoutKind::Sequence { .. } | VmLayoutKind::RustLeaf | VmLayoutKind::Opaque => unsafe {
            (*ptr.cast::<Value>()).contains_mutable_reference()
        },
        VmLayoutKind::VmCollection { entry_layout, .. } => {
            let Some(entry_id) = *entry_layout else {
                return false;
            };
            if !layouts.get(entry_id).contains_refs() {
                return false;
            }
            let col = unsafe { &*ptr.cast::<VmCollection>() };
            let data = unsafe { &*col.cell().data.get() };
            let mut found = false;
            let _ = unsafe {
                data.for_each_entry_ptr::<()>(|entry_ptr| {
                    if !found && contains_mutable_ref(entry_ptr, entry_id, layouts) {
                        found = true;
                    }
                    Ok(())
                })
            };
            found
        }
        _ => false,
    }
}

/// Returns `true` iff any dynamic/raw container stored inside `ptr` currently holds an active
/// element or iterator borrow.
///
/// # Safety
/// `ptr` must hold an initialized value (or partially initialized aggregate per `flags`).
pub(in crate::image) unsafe fn has_active_dynamic_borrows(
    ptr: *const u8,
    layout_id: LayoutId,
    layouts: &LayoutTable,
) -> bool {
    let layout = layouts.get(layout_id);
    if !layout.needs_drop() {
        return false;
    }
    match &layout.kind {
        VmLayoutKind::Sequence { .. } | VmLayoutKind::RustLeaf | VmLayoutKind::Opaque => unsafe {
            (*ptr.cast::<Value>()).has_active_references()
        },
        VmLayoutKind::VmCollection { entry_layout, .. } => {
            let col = unsafe { &*ptr.cast::<VmCollection>() };
            if col.cell().has_active_borrows() {
                return true;
            }
            let Some(entry_id) = *entry_layout else {
                return false;
            };
            // Skip scanning primitive / String elements that cannot themselves hold container borrows.
            if matches!(
                layouts.get(entry_id).kind,
                VmLayoutKind::Unit
                    | VmLayoutKind::Bool
                    | VmLayoutKind::Integer(_)
                    | VmLayoutKind::Float(_)
                    | VmLayoutKind::Char
                    | VmLayoutKind::String
                    | VmLayoutKind::StrRef
                    | VmLayoutKind::SliceRef { .. }
                    | VmLayoutKind::VmRef { .. }
                    | VmLayoutKind::Callable
                    | VmLayoutKind::Host { .. }
            ) || !layouts.get(entry_id).needs_drop()
            {
                return false;
            }
            let data = unsafe { &*col.cell().data.get() };
            let mut active = false;
            let _ = unsafe {
                data.for_each_entry_ptr::<()>(|entry_ptr| {
                    if !active && has_active_dynamic_borrows(entry_ptr, entry_id, layouts) {
                        active = true;
                    }
                    Ok(())
                })
            };
            active
        }
        VmLayoutKind::Tuple { fields, .. } | VmLayoutKind::Record { fields, .. } => {
            fields.iter().any(|field| unsafe {
                has_active_dynamic_borrows(ptr.add(field.offset as usize), field.layout_id, layouts)
            })
        }
        VmLayoutKind::Array {
            item,
            length,
            stride,
            ..
        } => {
            layouts.get(*item).needs_drop()
                && (0..*length).any(|index| unsafe {
                    has_active_dynamic_borrows(ptr.add(index * (*stride as usize)), *item, layouts)
                })
        }
        VmLayoutKind::Option { item, item_offset } => {
            (unsafe { *ptr }) == 1
                && unsafe {
                    has_active_dynamic_borrows(ptr.add(*item_offset as usize), *item, layouts)
                }
        }
        VmLayoutKind::Result {
            ok,
            err,
            payload_offset,
        } => {
            let off = *payload_offset as usize;
            match unsafe { *ptr.cast::<u32>() } {
                0 => unsafe { has_active_dynamic_borrows(ptr.add(off), *ok, layouts) },
                1 => unsafe { has_active_dynamic_borrows(ptr.add(off), *err, layouts) },
                _ => false,
            }
        }
        VmLayoutKind::Variant {
            payload_offset,
            variants,
            ..
        } => {
            let tag = unsafe { *ptr.cast::<u32>() };
            variants.get(tag as usize).is_some_and(|case| unsafe {
                has_active_dynamic_borrows(
                    ptr.add(*payload_offset as usize),
                    case.payload_layout,
                    layouts,
                )
            })
        }
        _ => false,
    }
}
