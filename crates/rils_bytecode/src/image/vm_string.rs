//! 24-byte Small-String Optimized (SSO) owned VM string representation.
//!
//! `VmString` matches `std::string::String`'s exact size (24 bytes on 64-bit,
//! 12 bytes on 32-bit) and alignment while storing UTF-8 strings up to 23 bytes
//! (11 bytes on 32-bit) inline with zero heap allocation, zero deallocation on
//! drop, and single-memcpy inline cloning.
//!
//! Layout invariants:
//! - No self-referential pointers: unborrowed `VmString` values can be moved
//!   bitwise via `ptr::copy_nonoverlapping`.
//! - While borrowed (`&string` / `&str` via `VmRef` / `VmStrRef`), the owning
//!   slot or container is pinned by `BorrowHeader` / `ContainerBorrowLease`, so
//!   inline byte addresses remain stable for the entire borrow lifetime.
//! - On little-endian targets, the tag bit is the MSB (`0x80`) of the final byte
//!   (byte 23 on 64-bit), which coincides with the MSB of `HeapRepr::cap_tagged`.
//!   Since Rust allocations cannot exceed `isize::MAX`, valid heap capacities
//!   always have MSB == 0 before tagging, and inline lengths (`0..=23`) always
//!   have bit 7 == 0.

use std::{
    cmp::Ordering,
    fmt,
    mem::{ManuallyDrop, align_of, size_of},
    ops::Deref,
    ptr::{self, NonNull},
    slice,
};

const STORAGE_BYTES: usize = size_of::<usize>() * 3;
pub(in crate::image) const INLINE_CAP: usize = STORAGE_BYTES - 1;
const HEAP_CAP_TAG: usize = 1usize << (usize::BITS - 1);

#[repr(C)]
#[derive(Clone, Copy)]
struct HeapRepr {
    ptr: NonNull<u8>,
    len: usize,
    cap_tagged: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct InlineRepr {
    buf: [u8; INLINE_CAP],
    len_tag: u8,
}

#[repr(C)]
union VmStringRepr {
    inline: InlineRepr,
    heap: HeapRepr,
    raw: [u8; STORAGE_BYTES],
}

/// Owned VM string with 23-byte inline SSO storage (24 bytes total on 64-bit).
#[repr(transparent)]
pub(in crate::image) struct VmString {
    repr: VmStringRepr,
}

const _: () = assert!(size_of::<VmString>() == size_of::<String>());
const _: () = assert!(align_of::<VmString>() == align_of::<String>());
const _: () = assert!(size_of::<HeapRepr>() == STORAGE_BYTES);
const _: () = assert!(size_of::<InlineRepr>() == STORAGE_BYTES);

#[inline(always)]
const fn encode_inline_len(len: usize) -> u8 {
    debug_assert!(len <= INLINE_CAP);
    #[cfg(target_endian = "little")]
    {
        len as u8
    }
    #[cfg(target_endian = "big")]
    {
        (len as u8) << 1
    }
}

#[inline(always)]
const fn decode_inline_len(tag: u8) -> usize {
    #[cfg(target_endian = "little")]
    {
        tag as usize
    }
    #[cfg(target_endian = "big")]
    {
        (tag >> 1) as usize
    }
}

#[inline(always)]
const fn encode_heap_cap(cap: usize) -> usize {
    debug_assert!(cap > 0 && cap < HEAP_CAP_TAG);
    #[cfg(target_endian = "little")]
    {
        cap | HEAP_CAP_TAG
    }
    #[cfg(target_endian = "big")]
    {
        (cap << 1) | 1
    }
}

#[inline(always)]
const fn decode_heap_cap(cap_tagged: usize) -> usize {
    #[cfg(target_endian = "little")]
    {
        cap_tagged & !HEAP_CAP_TAG
    }
    #[cfg(target_endian = "big")]
    {
        cap_tagged >> 1
    }
}

#[inline(always)]
const fn is_heap_tag(tag_byte: u8) -> bool {
    #[cfg(target_endian = "little")]
    {
        (tag_byte & 0x80) != 0
    }
    #[cfg(target_endian = "big")]
    {
        (tag_byte & 0x01) != 0
    }
}

impl VmString {
    /// Creates an empty inline `VmString` without allocating.
    #[inline(always)]
    pub(in crate::image) const fn new() -> Self {
        Self {
            repr: VmStringRepr {
                inline: InlineRepr {
                    buf: [0; INLINE_CAP],
                    len_tag: 0,
                },
            },
        }
    }

    /// Creates a `VmString` from a `&str`, storing `<= INLINE_CAP` bytes inline
    /// with zero heap allocations.
    #[inline]
    #[allow(clippy::should_implement_trait)]
    pub(in crate::image) fn from_str(s: &str) -> Self {
        let bytes = s.as_bytes();
        if bytes.len() <= INLINE_CAP {
            let mut buf = [0u8; INLINE_CAP];
            unsafe {
                ptr::copy_nonoverlapping(bytes.as_ptr(), buf.as_mut_ptr(), bytes.len());
            }
            Self {
                repr: VmStringRepr {
                    inline: InlineRepr {
                        buf,
                        len_tag: encode_inline_len(bytes.len()),
                    },
                },
            }
        } else {
            Self::from_heap_string(s.to_owned())
        }
    }

    /// Adopts an owned Rust `String` with zero extra allocations or copies:
    /// empty zero-capacity strings become inline; heap-backed strings retain
    /// their existing buffer directly.
    #[inline]
    pub(in crate::image) fn from_owned(s: String) -> Self {
        if s.capacity() == 0 {
            Self::new()
        } else {
            Self::from_heap_string(s)
        }
    }

    /// Lowercases `s`, staying inline with zero heap allocation for short ASCII inputs.
    #[inline]
    pub(in crate::image) fn from_lowercase(s: &str) -> Self {
        if s.is_ascii() && s.len() <= INLINE_CAP {
            let mut buf = [0u8; INLINE_CAP];
            for (dst, &b) in buf.iter_mut().zip(s.as_bytes()) {
                *dst = b.to_ascii_lowercase();
            }
            Self {
                repr: VmStringRepr {
                    inline: InlineRepr {
                        buf,
                        len_tag: encode_inline_len(s.len()),
                    },
                },
            }
        } else {
            Self::from_owned(s.to_lowercase())
        }
    }

    /// Uppercases `s`, staying inline with zero heap allocation for short ASCII inputs.
    #[inline]
    pub(in crate::image) fn from_uppercase(s: &str) -> Self {
        if s.is_ascii() && s.len() <= INLINE_CAP {
            let mut buf = [0u8; INLINE_CAP];
            for (dst, &b) in buf.iter_mut().zip(s.as_bytes()) {
                *dst = b.to_ascii_uppercase();
            }
            Self {
                repr: VmStringRepr {
                    inline: InlineRepr {
                        buf,
                        len_tag: encode_inline_len(s.len()),
                    },
                },
            }
        } else {
            Self::from_owned(s.to_uppercase())
        }
    }

    /// Repeats `s` `count` times, staying inline with zero heap allocation when
    /// the total byte length fits within `INLINE_CAP`.
    #[inline]
    pub(in crate::image) fn repeat_str(s: &str, count: usize) -> Self {
        let bytes = s.as_bytes();
        if let Some(total) = bytes.len().checked_mul(count)
            && total <= INLINE_CAP
        {
            let mut buf = [0u8; INLINE_CAP];
            let mut offset = 0;
            for _ in 0..count {
                unsafe {
                    ptr::copy_nonoverlapping(
                        bytes.as_ptr(),
                        buf.as_mut_ptr().add(offset),
                        bytes.len(),
                    );
                }
                offset += bytes.len();
            }
            Self {
                repr: VmStringRepr {
                    inline: InlineRepr {
                        buf,
                        len_tag: encode_inline_len(total),
                    },
                },
            }
        } else {
            Self::from_owned(s.repeat(count))
        }
    }

    #[inline]
    fn from_heap_string(s: String) -> Self {
        let len = s.len();
        let cap = s.capacity();
        debug_assert!(cap > 0 && cap < HEAP_CAP_TAG);
        let mut s = ManuallyDrop::new(s);
        let ptr = unsafe { NonNull::new_unchecked(s.as_mut_ptr()) };
        Self {
            repr: VmStringRepr {
                heap: HeapRepr {
                    ptr,
                    len,
                    cap_tagged: encode_heap_cap(cap),
                },
            },
        }
    }

    #[inline(always)]
    pub(in crate::image) fn is_heap(&self) -> bool {
        is_heap_tag(unsafe { self.repr.raw[INLINE_CAP] })
    }

    #[inline(always)]
    fn inline_len(&self) -> usize {
        debug_assert!(!self.is_heap());
        decode_inline_len(unsafe { self.repr.inline.len_tag })
    }

    #[inline(always)]
    #[allow(dead_code)]
    pub(in crate::image) fn len(&self) -> usize {
        if self.is_heap() {
            unsafe { self.repr.heap.len }
        } else {
            self.inline_len()
        }
    }

    #[inline(always)]
    #[allow(dead_code)]
    pub(in crate::image) fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[inline(always)]
    pub(in crate::image) fn as_bytes(&self) -> &[u8] {
        if self.is_heap() {
            unsafe {
                let heap = self.repr.heap;
                slice::from_raw_parts(heap.ptr.as_ptr(), heap.len)
            }
        } else {
            let len = self.inline_len();
            unsafe { &self.repr.inline.buf[..len] }
        }
    }

    #[inline(always)]
    pub(in crate::image) fn as_str(&self) -> &str {
        // SAFETY: all constructors and mutators maintain valid UTF-8.
        unsafe { std::str::from_utf8_unchecked(self.as_bytes()) }
    }

    /// Converts into an owned `std::string::String`.
    /// Heap-backed strings transfer ownership with zero allocation/copy.
    #[inline]
    pub(in crate::image) fn into_string(self) -> String {
        if self.is_heap() {
            let this = ManuallyDrop::new(self);
            let heap = unsafe { this.repr.heap };
            let cap = decode_heap_cap(heap.cap_tagged);
            unsafe { String::from_raw_parts(heap.ptr.as_ptr(), heap.len, cap) }
        } else {
            self.as_str().to_owned()
        }
    }

    #[inline]
    unsafe fn take_heap_string(&mut self) -> String {
        debug_assert!(self.is_heap());
        let heap = unsafe { self.repr.heap };
        // Leave `self` as an empty inline string immediately for unwind safety.
        self.repr = VmStringRepr {
            inline: InlineRepr {
                buf: [0; INLINE_CAP],
                len_tag: 0,
            },
        };
        let cap = decode_heap_cap(heap.cap_tagged);
        unsafe { String::from_raw_parts(heap.ptr.as_ptr(), heap.len, cap) }
    }

    #[inline]
    pub(in crate::image) fn push(&mut self, ch: char) {
        let mut utf8 = [0u8; 4];
        let encoded = ch.encode_utf8(&mut utf8);
        self.push_str(encoded);
    }

    #[inline]
    pub(in crate::image) fn push_str(&mut self, s: &str) {
        if s.is_empty() {
            return;
        }
        if !self.is_heap() {
            let cur_len = self.inline_len();
            if let Some(new_len) = cur_len.checked_add(s.len())
                && new_len <= INLINE_CAP
            {
                unsafe {
                    ptr::copy_nonoverlapping(
                        s.as_ptr(),
                        self.repr.inline.buf.as_mut_ptr().add(cur_len),
                        s.len(),
                    );
                    self.repr.inline.len_tag = encode_inline_len(new_len);
                }
                return;
            }
            let total = cur_len
                .checked_add(s.len())
                .expect("VmString capacity overflow");
            let mut heap = String::with_capacity(total.max(32));
            heap.push_str(self.as_str());
            heap.push_str(s);
            *self = Self::from_heap_string(heap);
        } else {
            let mut heap = unsafe { self.take_heap_string() };
            heap.push_str(s);
            *self = Self::from_heap_string(heap);
        }
    }

    #[inline]
    pub(in crate::image) fn clear(&mut self) {
        if self.is_heap() {
            self.repr.heap.len = 0;
        } else {
            self.repr.inline.len_tag = 0;
        }
    }

    #[inline]
    pub(in crate::image) fn with_capacity(capacity: usize) -> Self {
        if capacity <= INLINE_CAP {
            Self::new()
        } else {
            Self::from_heap_string(String::with_capacity(capacity))
        }
    }

    #[inline]
    pub(in crate::image) fn capacity(&self) -> usize {
        if self.is_heap() {
            decode_heap_cap(unsafe { self.repr.heap.cap_tagged })
        } else {
            INLINE_CAP
        }
    }

    #[inline]
    pub(in crate::image) fn reserve(&mut self, additional: usize) {
        if !self.is_heap() {
            let cur_len = self.inline_len();
            if cur_len
                .checked_add(additional)
                .is_some_and(|total| total <= INLINE_CAP)
            {
                return;
            }
            let total = cur_len
                .checked_add(additional)
                .expect("VmString capacity overflow");
            let mut heap = String::with_capacity(total);
            heap.push_str(self.as_str());
            *self = Self::from_heap_string(heap);
        } else {
            let mut heap = unsafe { self.take_heap_string() };
            heap.reserve(additional);
            *self = Self::from_heap_string(heap);
        }
    }

    #[inline]
    pub(in crate::image) fn shrink_to_fit(&mut self) {
        if self.is_heap() {
            let mut heap = unsafe { self.take_heap_string() };
            if heap.len() <= INLINE_CAP {
                *self = Self::from_str(&heap);
            } else {
                heap.shrink_to_fit();
                *self = Self::from_heap_string(heap);
            }
        }
    }

    #[inline]
    pub(in crate::image) fn pop(&mut self) -> Option<char> {
        let ch = self.as_str().chars().next_back()?;
        let new_len = self.len() - ch.len_utf8();
        if self.is_heap() {
            self.repr.heap.len = new_len;
        } else {
            self.repr.inline.len_tag = encode_inline_len(new_len);
        }
        Some(ch)
    }

    #[inline]
    pub(in crate::image) fn truncate(&mut self, new_len: usize) -> Result<(), String> {
        let len = self.len();
        if new_len >= len {
            return Ok(());
        }
        if !self.as_str().is_char_boundary(new_len) {
            return Err(format!(
                "byte index {new_len} is not a char boundary in string of length {len}"
            ));
        }
        if self.is_heap() {
            self.repr.heap.len = new_len;
        } else {
            self.repr.inline.len_tag = encode_inline_len(new_len);
        }
        Ok(())
    }

    #[inline]
    pub(in crate::image) fn insert(&mut self, idx: usize, ch: char) -> Result<(), String> {
        let mut utf8 = [0u8; 4];
        self.insert_str(idx, ch.encode_utf8(&mut utf8))
    }

    #[inline]
    pub(in crate::image) fn insert_str(&mut self, idx: usize, s: &str) -> Result<(), String> {
        let len = self.len();
        if idx > len {
            return Err(format!(
                "insertion index {idx} is out of bounds for string of length {len}"
            ));
        }
        if !self.as_str().is_char_boundary(idx) {
            return Err(format!(
                "byte index {idx} is not a char boundary in string of length {len}"
            ));
        }
        if s.is_empty() {
            return Ok(());
        }
        if !self.is_heap() {
            if let Some(new_len) = len.checked_add(s.len())
                && new_len <= INLINE_CAP
            {
                unsafe {
                    let buf = &mut self.repr.inline.buf;
                    buf.copy_within(idx..len, idx + s.len());
                    buf[idx..idx + s.len()].copy_from_slice(s.as_bytes());
                    self.repr.inline.len_tag = encode_inline_len(new_len);
                }
                return Ok(());
            }
            let total = len
                .checked_add(s.len())
                .expect("VmString capacity overflow");
            let mut heap = String::with_capacity(total.max(32));
            heap.push_str(self.as_str());
            heap.insert_str(idx, s);
            *self = Self::from_heap_string(heap);
        } else {
            let mut heap = unsafe { self.take_heap_string() };
            heap.insert_str(idx, s);
            *self = Self::from_heap_string(heap);
        }
        Ok(())
    }

    #[inline]
    pub(in crate::image) fn remove(&mut self, idx: usize) -> Result<char, String> {
        let len = self.len();
        if idx >= len {
            return Err(format!(
                "removal index {idx} is out of bounds for string of length {len}"
            ));
        }
        if !self.as_str().is_char_boundary(idx) {
            return Err(format!(
                "byte index {idx} is not a char boundary in string of length {len}"
            ));
        }
        if !self.is_heap() {
            let ch = self.as_str()[idx..].chars().next().expect("idx < len");
            let ch_len = ch.len_utf8();
            let new_len = len - ch_len;
            unsafe {
                let buf = &mut self.repr.inline.buf;
                buf.copy_within(idx + ch_len..len, idx);
                self.repr.inline.len_tag = encode_inline_len(new_len);
            }
            Ok(ch)
        } else {
            let mut heap = unsafe { self.take_heap_string() };
            let ch = heap.remove(idx);
            *self = Self::from_heap_string(heap);
            Ok(ch)
        }
    }

    #[inline]
    pub(in crate::image) fn split_off(&mut self, at: usize) -> Result<Self, String> {
        let len = self.len();
        if at > len {
            return Err(format!(
                "split index {at} is out of bounds for string of length {len}"
            ));
        }
        if !self.as_str().is_char_boundary(at) {
            return Err(format!(
                "byte index {at} is not a char boundary in string of length {len}"
            ));
        }
        let tail = Self::from_str(&self.as_str()[at..]);
        if self.is_heap() {
            self.repr.heap.len = at;
        } else {
            self.repr.inline.len_tag = encode_inline_len(at);
        }
        Ok(tail)
    }
}

impl Default for VmString {
    #[inline(always)]
    fn default() -> Self {
        Self::new()
    }
}

impl Clone for VmString {
    #[inline]
    fn clone(&self) -> Self {
        if !self.is_heap() {
            Self {
                repr: VmStringRepr {
                    inline: unsafe { self.repr.inline },
                },
            }
        } else {
            // Re-inlines heap strings that were shortened/cleared to <= INLINE_CAP.
            Self::from_str(self.as_str())
        }
    }
}

impl Drop for VmString {
    #[inline]
    fn drop(&mut self) {
        if self.is_heap() {
            unsafe {
                let heap = self.repr.heap;
                let cap = decode_heap_cap(heap.cap_tagged);
                drop(String::from_raw_parts(heap.ptr.as_ptr(), heap.len, cap));
            }
        }
    }
}

impl Deref for VmString {
    type Target = str;

    #[inline(always)]
    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl AsRef<str> for VmString {
    #[inline(always)]
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl PartialEq for VmString {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.as_bytes() == other.as_bytes()
    }
}

impl Eq for VmString {}

impl PartialEq<str> for VmString {
    #[inline]
    fn eq(&self, other: &str) -> bool {
        self.as_bytes() == other.as_bytes()
    }
}

impl PartialEq<&str> for VmString {
    #[inline]
    fn eq(&self, other: &&str) -> bool {
        self.as_bytes() == other.as_bytes()
    }
}

impl PartialOrd for VmString {
    #[inline]
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for VmString {
    #[inline]
    fn cmp(&self, other: &Self) -> Ordering {
        self.as_str().cmp(other.as_str())
    }
}

impl fmt::Display for VmString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Debug for VmString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), f)
    }
}

impl fmt::Write for VmString {
    #[inline]
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.push_str(s);
        Ok(())
    }
}

impl From<&str> for VmString {
    #[inline]
    fn from(value: &str) -> Self {
        Self::from_str(value)
    }
}

impl From<String> for VmString {
    #[inline]
    fn from(value: String) -> Self {
        Self::from_owned(value)
    }
}

impl From<VmString> for String {
    #[inline]
    fn from(value: VmString) -> Self {
        value.into_string()
    }
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use super::*;

    #[test]
    fn layout_matches_std_string() {
        assert_eq!(size_of::<VmString>(), size_of::<String>());
        assert_eq!(align_of::<VmString>(), align_of::<String>());
        #[cfg(target_pointer_width = "64")]
        {
            assert_eq!(size_of::<VmString>(), 24);
            assert_eq!(align_of::<VmString>(), 8);
            assert_eq!(INLINE_CAP, 23);
        }
    }

    #[test]
    fn inline_and_heap_boundary_round_trips() {
        let empty = VmString::new();
        assert!(!empty.is_heap());
        assert_eq!(empty.len(), 0);
        assert!(empty.is_empty());
        assert_eq!(empty.as_str(), "");
        assert_eq!(empty.into_string(), "");

        for len in [1, 7, 15, INLINE_CAP - 1, INLINE_CAP] {
            let text = "a".repeat(len);
            let s = VmString::from_str(&text);
            assert!(!s.is_heap(), "length {len} must stay inline");
            assert_eq!(s.len(), len);
            assert_eq!(s.as_str(), text);
            let cloned = s.clone();
            assert!(!cloned.is_heap());
            assert_eq!(cloned, s);
            assert_eq!(s.into_string(), text);
        }

        for len in [INLINE_CAP + 1, INLINE_CAP + 2, 64, 256] {
            let text = "b".repeat(len);
            let s = VmString::from_str(&text);
            assert!(s.is_heap(), "length {len} must promote to heap");
            assert_eq!(s.len(), len);
            assert_eq!(s.as_str(), text);
            let cloned = s.clone();
            assert!(cloned.is_heap());
            assert_eq!(cloned, s);
            assert_eq!(s.into_string(), text);
        }
    }

    #[test]
    fn push_transitions_inline_to_heap_including_multibyte_utf8() {
        let mut s = VmString::new();
        assert!(!s.is_heap());
        s.push_str("key_");
        assert!(!s.is_heap());
        // 4 bytes + 6 * 3 bytes ("中") = 22 bytes (still inline on 64-bit)
        for _ in 0..6 {
            s.push('中');
        }
        assert_eq!(s.len(), 22);
        #[cfg(target_pointer_width = "64")]
        assert!(!s.is_heap());

        // Pushing a 4-byte emoji crosses 22 -> 26 bytes and promotes cleanly.
        s.push('🦀');
        assert_eq!(s.len(), 26);
        assert!(s.is_heap());
        assert_eq!(s.as_str(), "key_中中中中中中🦀");

        // Subsequent pushes stay on heap and preserve UTF-8.
        s.push_str("_tail_extra");
        assert!(s.is_heap());
        assert_eq!(s.as_str(), "key_中中中中中中🦀_tail_extra");

        // Clear keeps heap buffer without leaking, and clone re-inlines the empty string.
        s.clear();
        assert!(s.is_heap());
        assert_eq!(s.len(), 0);
        assert_eq!(s.as_str(), "");
        let cloned_empty = s.clone();
        assert!(!cloned_empty.is_heap());
        assert_eq!(cloned_empty.as_str(), "");

        // Reusing cleared heap buffer works cleanly.
        s.push_str("reused");
        assert_eq!(s.as_str(), "reused");
    }

    #[test]
    fn from_owned_adopts_heap_and_helpers_stay_inline() {
        let zero_cap = VmString::from_owned(String::new());
        assert!(!zero_cap.is_heap());

        let owned = String::from("adopted");
        let orig_ptr = owned.as_ptr();
        let adopted = VmString::from_owned(owned);
        assert!(adopted.is_heap());
        assert_eq!(adopted.as_str().as_ptr(), orig_ptr);
        let back = adopted.into_string();
        assert_eq!(back.as_ptr(), orig_ptr);
        assert_eq!(back, "adopted");

        let lower = VmString::from_lowercase("Hello_World_123");
        assert!(!lower.is_heap());
        assert_eq!(lower.as_str(), "hello_world_123");

        let upper = VmString::from_uppercase("Hello_World_123");
        assert!(!upper.is_heap());
        assert_eq!(upper.as_str(), "HELLO_WORLD_123");

        let rep_short = VmString::repeat_str("ab", 5);
        assert!(!rep_short.is_heap());
        assert_eq!(rep_short.as_str(), "ababababab");

        let rep_long = VmString::repeat_str("abcd", 10);
        assert!(rep_long.is_heap());
        assert_eq!(rep_long.len(), 40);

        let mut fmt_out = VmString::new();
        write!(&mut fmt_out, "k_{}", 42).unwrap();
        assert!(!fmt_out.is_heap());
        assert_eq!(fmt_out.as_str(), "k_42");
    }

    #[test]
    fn bitwise_move_of_inline_and_heap_strings_is_valid() {
        let inline = VmString::from_str("short_key_01");
        let mut dst_inline = std::mem::MaybeUninit::<VmString>::uninit();
        unsafe {
            ptr::copy_nonoverlapping(
                (&inline as *const VmString).cast::<u8>(),
                dst_inline.as_mut_ptr().cast::<u8>(),
                size_of::<VmString>(),
            );
            std::mem::forget(inline);
            let moved = dst_inline.assume_init();
            assert!(!moved.is_heap());
            assert_eq!(moved.as_str(), "short_key_01");
        }

        let heap = VmString::from_str("this_string_is_definitely_longer_than_23_bytes");
        let mut dst_heap = std::mem::MaybeUninit::<VmString>::uninit();
        unsafe {
            ptr::copy_nonoverlapping(
                (&heap as *const VmString).cast::<u8>(),
                dst_heap.as_mut_ptr().cast::<u8>(),
                size_of::<VmString>(),
            );
            std::mem::forget(heap);
            let moved = dst_heap.assume_init();
            assert!(moved.is_heap());
            assert_eq!(
                moved.as_str(),
                "this_string_is_definitely_longer_than_23_bytes"
            );
        }
    }
}
