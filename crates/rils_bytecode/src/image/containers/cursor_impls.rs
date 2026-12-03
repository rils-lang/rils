//! Zero-boxing `next_into_slot` and `Drop` implementations for [`super::VmCursor`].

use std::{
    ptr::{self, NonNull},
    rc::Rc,
};

use rils_native::LayoutId;

use crate::image::{
    borrow::{BorrowHeader, DynamicRefGuard, VmRef, VmRefKind, VmStrRef},
    bridge,
    instance::LinkedBytecodeInner,
    raw_ops,
};

use super::{RawCollectionData, VmCursor, VmCursorState};

impl Drop for VmCursorState {
    fn drop(&mut self) {
        match self {
            Self::StrSplit { source, .. }
            | Self::StrChars { source, .. }
            | Self::StrBytes { source, .. }
            | Self::StrLines { source, .. } => {
                unsafe { source.drop_ref() };
            }
            Self::SliceBorrow { slice, .. } => {
                unsafe { slice.drop_ref() };
            }
            Self::SeqOwned { cell, index } => {
                // SAFETY: `SeqOwned` exclusively owns `cell` after `into_iter(self)`.
                let data = unsafe { &mut *cell.data.get() };
                let buf = match data {
                    RawCollectionData::Vec(b) | RawCollectionData::Heap(b) => b,
                    RawCollectionData::HashMap(t) | RawCollectionData::HashSet(t) => &mut t.entries,
                    _ => return,
                };
                let len = buf.len();
                if *index < len {
                    unsafe { buf.drop_range(*index, len, &cell.layouts) };
                }
                buf.set_len_zero();
            }
            Self::OrderedOwned {
                cell,
                chunk_idx,
                elem_idx,
            } => {
                // SAFETY: `OrderedOwned` exclusively owns `cell` after `into_iter(self)`.
                let data = unsafe { &mut *cell.data.get() };
                let ordered = match data {
                    RawCollectionData::BTreeMap(o) | RawCollectionData::BTreeSet(o) => o,
                    _ => return,
                };
                for c in 0..(*chunk_idx).min(ordered.chunks.len()) {
                    ordered.chunks[c].set_len_zero();
                }
                if let Some(chunk) = ordered.chunks.get_mut(*chunk_idx) {
                    let len = chunk.len();
                    if *elem_idx < len {
                        unsafe { chunk.drop_range(*elem_idx, len, &cell.layouts) };
                    }
                    chunk.set_len_zero();
                }
                // Chunks after `chunk_idx` still hold all elements and are dropped by `RawCollectionCell::drop`.
            }
            _ => {}
        }
    }
}

impl VmCursor {
    /// Checks whether any reference contained inside this cursor escapes `max_allowed_depth`.
    pub(in crate::image) fn check_ref_escape(
        &self,
        max_allowed_depth: u16,
    ) -> Result<(), &'static str> {
        match self.0.as_ref() {
            VmCursorState::StrSplit { source, .. }
            | VmCursorState::StrChars { source, .. }
            | VmCursorState::StrBytes { source, .. }
            | VmCursorState::StrLines { source, .. } => {
                let depth = unsafe { source.frame_depth() };
                if depth != BorrowHeader::STATIC_DEPTH && depth > max_allowed_depth {
                    return Err("reference cannot escape its lexical scope");
                }
                Ok(())
            }
            VmCursorState::SliceBorrow { slice, .. } => {
                let depth = unsafe { slice.frame_depth() };
                if depth != BorrowHeader::STATIC_DEPTH && depth > max_allowed_depth {
                    return Err("reference cannot escape its lexical scope");
                }
                Ok(())
            }
            VmCursorState::SeqBorrow { lease, .. }
            | VmCursorState::MapBorrow { lease, .. }
            | VmCursorState::OrderedSetBorrow { lease, .. }
            | VmCursorState::OrderedMapBorrow { lease, .. } => {
                if lease.root_depth != BorrowHeader::STATIC_DEPTH
                    && lease.root_depth > max_allowed_depth
                {
                    return Err("reference cannot escape its lexical scope");
                }
                Ok(())
            }
            VmCursorState::SeqOwned { cell, index } => {
                let data = unsafe { &*cell.data.get() };
                let entry_layout = data.entry_layout();
                if !cell.layouts.get(entry_layout).contains_refs() {
                    return Ok(());
                }
                let buf = match data {
                    RawCollectionData::Vec(b) | RawCollectionData::Heap(b) => b,
                    RawCollectionData::HashMap(t) | RawCollectionData::HashSet(t) => &t.entries,
                    _ => return Ok(()),
                };
                for i in *index..buf.len() {
                    unsafe {
                        raw_ops::check_no_ref_escape(
                            buf.elem_ptr(i),
                            entry_layout,
                            max_allowed_depth,
                            &cell.layouts,
                        )?;
                    }
                }
                Ok(())
            }
            VmCursorState::DequeOwned { cell } => {
                let data = unsafe { &*cell.data.get() };
                let entry_layout = data.entry_layout();
                if !cell.layouts.get(entry_layout).contains_refs() {
                    return Ok(());
                }
                unsafe {
                    data.for_each_entry_ptr(|ptr| {
                        raw_ops::check_no_ref_escape(
                            ptr,
                            entry_layout,
                            max_allowed_depth,
                            &cell.layouts,
                        )
                    })
                }
            }
            VmCursorState::OrderedOwned {
                cell,
                chunk_idx,
                elem_idx,
            } => {
                let data = unsafe { &*cell.data.get() };
                let entry_layout = data.entry_layout();
                if !cell.layouts.get(entry_layout).contains_refs() {
                    return Ok(());
                }
                let ordered = match data {
                    RawCollectionData::BTreeMap(o) | RawCollectionData::BTreeSet(o) => o,
                    _ => return Ok(()),
                };
                for (ci, chunk) in ordered.chunks.iter().enumerate().skip(*chunk_idx) {
                    let start = if ci == *chunk_idx { *elem_idx } else { 0 };
                    for ei in start..chunk.len() {
                        unsafe {
                            raw_ops::check_no_ref_escape(
                                chunk.elem_ptr(ei),
                                entry_layout,
                                max_allowed_depth,
                                &cell.layouts,
                            )?;
                        }
                    }
                }
                Ok(())
            }
            VmCursorState::Dynamic(val) => {
                raw_ops::check_value_ref_escape_pub(val, max_allowed_depth)
            }
        }
    }

    /// Advances the cursor, writing the next yielded item directly into uninitialized `dst_ptr`
    /// and returning `Ok(true)`, or `Ok(false)` when exhausted.
    ///
    /// # Safety
    /// `dst_ptr` must point to properly aligned uninitialized storage matching `dst_layout`.
    #[inline]
    pub(in crate::image) unsafe fn next_into_slot(
        &mut self,
        dst_ptr: *mut u8,
        dst_layout: LayoutId,
        linked: &Rc<LinkedBytecodeInner>,
    ) -> Result<bool, String> {
        match self.0.as_mut() {
            VmCursorState::StrSplit {
                source,
                pattern,
                offset,
                started,
                finished,
            } => {
                if *finished {
                    return Ok(false);
                }
                let text = unsafe { source.as_str() };
                let (start, end) = if pattern.is_empty() {
                    if !*started {
                        *started = true;
                        (0, 0)
                    } else if let Some(ch) = text[*offset..].chars().next() {
                        let start = *offset;
                        let end = start + ch.len_utf8();
                        *offset = end;
                        (start, end)
                    } else {
                        *finished = true;
                        (text.len(), text.len())
                    }
                } else {
                    let start = *offset;
                    let rest = &text[start..];
                    if let Some(rel_end) = rest.find(pattern.as_ref()) {
                        *offset = start + rel_end + pattern.len();
                        (start, start + rel_end)
                    } else {
                        *finished = true;
                        (start, text.len())
                    }
                };
                let item = unsafe { source.subslice(start, end) }.map_err(str::to_owned)?;
                unsafe { ptr::write(dst_ptr.cast::<VmStrRef>(), item) };
                Ok(true)
            }
            VmCursorState::StrChars { source, offset } => {
                let text = unsafe { source.as_str() };
                let Some(ch) = text.get(*offset..).and_then(|s| s.chars().next()) else {
                    return Ok(false);
                };
                *offset += ch.len_utf8();
                unsafe { ptr::write(dst_ptr.cast::<char>(), ch) };
                Ok(true)
            }
            VmCursorState::StrBytes { source, offset } => {
                let text = unsafe { source.as_str() };
                let Some(&byte) = text.as_bytes().get(*offset) else {
                    return Ok(false);
                };
                *offset += 1;
                unsafe { *dst_ptr = byte };
                Ok(true)
            }
            VmCursorState::StrLines { source, offset } => {
                let text = unsafe { source.as_str() };
                let Some(rest) = text.get(*offset..) else {
                    return Ok(false);
                };
                if rest.is_empty() {
                    return Ok(false);
                }
                let start = *offset;
                let rel_end = rest.find('\n').unwrap_or(rest.len());
                let line_len = if rel_end > 0 && rest.as_bytes()[rel_end - 1] == b'\r' {
                    rel_end - 1
                } else {
                    rel_end
                };
                *offset = start + rel_end + usize::from(rel_end < rest.len());
                let item =
                    unsafe { source.subslice(start, start + line_len) }.map_err(str::to_owned)?;
                unsafe { ptr::write(dst_ptr.cast::<VmStrRef>(), item) };
                Ok(true)
            }
            VmCursorState::SliceBorrow {
                slice,
                stride,
                index,
            } => {
                if *index >= slice.len {
                    return Ok(false);
                }
                let cur = *index;
                *index += 1;
                let vm_ref = match slice.guard_kind() {
                    VmRefKind::Dynamic(guard) => {
                        let guard_ref = unsafe { &*guard };
                        let indexed =
                            guard_ref
                                .reference
                                .project_native_index(cur)?
                                .ok_or_else(|| {
                                    "slice cursor projection does not match its native reference"
                                        .to_owned()
                                })?;
                        let next_guard = unsafe {
                            DynamicRefGuard::new(
                                Rc::new(indexed),
                                guard_ref.root_depth,
                                guard_ref.root_header,
                            )
                        }
                        .map_err(str::to_owned)?;
                        VmRef::new_dynamic(next_guard, false)
                    }
                    _ => unsafe { slice.element_vm_ref(cur, *stride, false) }
                        .map_err(str::to_owned)?,
                };
                unsafe { ptr::write(dst_ptr.cast::<VmRef>(), vm_ref) };
                Ok(true)
            }
            VmCursorState::SeqBorrow { lease, index } => {
                let data = unsafe { &*lease.cell.data.get() };
                let buf = match data {
                    RawCollectionData::Vec(b) | RawCollectionData::Heap(b) => b,
                    RawCollectionData::HashSet(t) => &t.entries,
                    _ => return Err("invalid sequence borrow cursor".into()),
                };
                if *index >= buf.len() {
                    return Ok(false);
                }
                let elem_ptr = unsafe { buf.elem_ptr(*index) };
                *index += 1;
                let vm_ref = VmRef::new_container(
                    unsafe { NonNull::new_unchecked(elem_ptr) },
                    Rc::clone(lease),
                    false,
                );
                unsafe { ptr::write(dst_ptr.cast::<VmRef>(), vm_ref) };
                Ok(true)
            }
            VmCursorState::MapBorrow {
                lease,
                index,
                key_offset,
                val_offset,
                dst_ref0_offset,
                dst_ref1_offset,
            } => {
                let data = unsafe { &*lease.cell.data.get() };
                let RawCollectionData::HashMap(table) = data else {
                    return Err("invalid map borrow cursor".into());
                };
                if *index >= table.entries.len() {
                    return Ok(false);
                }
                let entry_ptr = unsafe { table.entries.elem_ptr(*index) };
                *index += 1;
                let k_ref = VmRef::new_container(
                    unsafe { NonNull::new_unchecked(entry_ptr.add(*key_offset as usize)) },
                    Rc::clone(lease),
                    false,
                );
                let v_ref = VmRef::new_container(
                    unsafe { NonNull::new_unchecked(entry_ptr.add(*val_offset as usize)) },
                    Rc::clone(lease),
                    false,
                );
                unsafe {
                    ptr::write(
                        dst_ptr.add(*dst_ref0_offset as usize).cast::<VmRef>(),
                        k_ref,
                    );
                    ptr::write(
                        dst_ptr.add(*dst_ref1_offset as usize).cast::<VmRef>(),
                        v_ref,
                    );
                }
                Ok(true)
            }
            VmCursorState::OrderedSetBorrow {
                lease,
                chunk_idx,
                elem_idx,
            } => {
                let data = unsafe { &*lease.cell.data.get() };
                let RawCollectionData::BTreeSet(ordered) = data else {
                    return Err("invalid ordered set borrow cursor".into());
                };
                while *chunk_idx < ordered.chunks.len()
                    && *elem_idx >= ordered.chunks[*chunk_idx].len()
                {
                    *chunk_idx += 1;
                    *elem_idx = 0;
                }
                let Some(chunk) = ordered.chunks.get(*chunk_idx) else {
                    return Ok(false);
                };
                let elem_ptr = unsafe { chunk.elem_ptr(*elem_idx) };
                *elem_idx += 1;
                let vm_ref = VmRef::new_container(
                    unsafe { NonNull::new_unchecked(elem_ptr) },
                    Rc::clone(lease),
                    false,
                );
                unsafe { ptr::write(dst_ptr.cast::<VmRef>(), vm_ref) };
                Ok(true)
            }
            VmCursorState::OrderedMapBorrow {
                lease,
                chunk_idx,
                elem_idx,
                key_offset,
                val_offset,
                dst_ref0_offset,
                dst_ref1_offset,
            } => {
                let data = unsafe { &*lease.cell.data.get() };
                let RawCollectionData::BTreeMap(ordered) = data else {
                    return Err("invalid ordered map borrow cursor".into());
                };
                while *chunk_idx < ordered.chunks.len()
                    && *elem_idx >= ordered.chunks[*chunk_idx].len()
                {
                    *chunk_idx += 1;
                    *elem_idx = 0;
                }
                let Some(chunk) = ordered.chunks.get(*chunk_idx) else {
                    return Ok(false);
                };
                let entry_ptr = unsafe { chunk.elem_ptr(*elem_idx) };
                *elem_idx += 1;
                let k_ref = VmRef::new_container(
                    unsafe { NonNull::new_unchecked(entry_ptr.add(*key_offset as usize)) },
                    Rc::clone(lease),
                    false,
                );
                let v_ref = VmRef::new_container(
                    unsafe { NonNull::new_unchecked(entry_ptr.add(*val_offset as usize)) },
                    Rc::clone(lease),
                    false,
                );
                unsafe {
                    ptr::write(
                        dst_ptr.add(*dst_ref0_offset as usize).cast::<VmRef>(),
                        k_ref,
                    );
                    ptr::write(
                        dst_ptr.add(*dst_ref1_offset as usize).cast::<VmRef>(),
                        v_ref,
                    );
                }
                Ok(true)
            }
            VmCursorState::SeqOwned { cell, index } => {
                let data = unsafe { &mut *cell.data.get() };
                let buf = match data {
                    RawCollectionData::Vec(b) | RawCollectionData::Heap(b) => b,
                    RawCollectionData::HashMap(t) | RawCollectionData::HashSet(t) => &mut t.entries,
                    _ => return Err("invalid owned sequence cursor".into()),
                };
                if *index >= buf.len() {
                    return Ok(false);
                }
                if buf.elem_size > 0 {
                    unsafe {
                        ptr::copy_nonoverlapping(buf.elem_ptr(*index), dst_ptr, buf.elem_size);
                    }
                }
                *index += 1;
                Ok(true)
            }
            VmCursorState::DequeOwned { cell } => {
                let data = unsafe { &mut *cell.data.get() };
                let RawCollectionData::Deque(deque) = data else {
                    return Err("invalid owned deque cursor".into());
                };
                Ok(unsafe { deque.pop_front_raw(dst_ptr) })
            }
            VmCursorState::OrderedOwned {
                cell,
                chunk_idx,
                elem_idx,
            } => {
                let data = unsafe { &mut *cell.data.get() };
                let ordered = match data {
                    RawCollectionData::BTreeMap(o) | RawCollectionData::BTreeSet(o) => o,
                    _ => return Err("invalid owned ordered cursor".into()),
                };
                while *chunk_idx < ordered.chunks.len()
                    && *elem_idx >= ordered.chunks[*chunk_idx].len()
                {
                    ordered.chunks[*chunk_idx].set_len_zero();
                    *chunk_idx += 1;
                    *elem_idx = 0;
                }
                let Some(chunk) = ordered.chunks.get(*chunk_idx) else {
                    return Ok(false);
                };
                if chunk.elem_size > 0 {
                    unsafe {
                        ptr::copy_nonoverlapping(
                            chunk.elem_ptr(*elem_idx),
                            dst_ptr,
                            chunk.elem_size,
                        );
                    }
                }
                *elem_idx += 1;
                Ok(true)
            }
            VmCursorState::Dynamic(iter_val) => {
                let item = rils_execution::iteration::next_builtin(iter_val)
                    .ok_or_else(|| format!("{} is not an iterator", iter_val.type_name()))??;
                match item {
                    Some(val) => {
                        unsafe { bridge::value_to_slot(val, dst_ptr, dst_layout, linked)? };
                        Ok(true)
                    }
                    None => Ok(false),
                }
            }
        }
    }
}
