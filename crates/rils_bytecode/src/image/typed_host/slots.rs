//! Strongly-typed zero-`Value` conversion traits between Rust types and linear VM slots.

use std::ptr;

use rils_execution::{RilsValue, Value};
use rils_native::{LayoutId, RawVmContext};

use crate::{
    image::VmString,
    types::{FloatType, IntegerType, Type},
};

/// Associates a Rust type with its canonical Rils compile-time [`Type`].
pub trait RilsType {
    /// Returns the Rils type corresponding to `Self`.
    ///
    /// Dynamic wildcard types such as [`RilsValue`] return [`Type::Unknown`].
    fn rils_type() -> Type;
}

/// Writes a Rust value directly into an uninitialized linear VM stack slot without boxing into
/// [`rils_execution::Value`].
///
/// # Safety
/// Implementations must write bytes strictly matching the target-platform layout of `layout`
/// (size, alignment, discriminant, and ownership semantics). On `Err`, `dst` must remain
/// uninitialized (any partially written subfields must be dropped before returning).
pub unsafe trait IntoRilsSlot: RilsType {
    /// Moves `self` into uninitialized aligned storage at `dst` described by `layout`.
    ///
    /// # Safety
    /// `dst` must point to properly aligned uninitialized memory sized for `layout`.
    unsafe fn write_to_slot(
        self,
        dst: *mut u8,
        layout: LayoutId,
        ctx: &mut dyn RawVmContext,
    ) -> Result<(), String>;
}

/// Reads a Rust value directly out of an initialized linear VM stack slot without boxing into
/// [`rils_execution::Value`].
///
/// # Safety
/// Implementations must read bytes strictly matching the target-platform layout of `layout`
/// and consume ownership of `src` (dropping any remaining live subfields on error).
pub unsafe trait FromRilsSlot: RilsType + Sized {
    /// Moves a value of `Self` out of initialized aligned storage at `src` described by `layout`.
    ///
    /// # Safety
    /// `src` must point to an initialized aligned value matching `layout`; ownership of `src`
    /// is consumed by this call (except for borrowed reference wrappers such as [`RefArg`]).
    unsafe fn read_from_slot(
        src: *mut u8,
        layout: LayoutId,
        ctx: &mut dyn RawVmContext,
    ) -> Result<Self, String>;
}

/// Reads a Rust value from a referenced Rils slot without moving ownership out of the target.
///
/// # Safety
/// Implementations must never move or drop the referenced bytes at `target`.
pub unsafe trait FromRilsRef: RilsType + Sized {
    /// Copies or clones `Self` from an initialized target pointer `target`.
    ///
    /// # Safety
    /// `target` must point to an initialized aligned value matching `inner_layout`.
    unsafe fn read_from_ref(
        target: *const u8,
        inner_layout: LayoutId,
        ctx: &mut dyn RawVmContext,
    ) -> Result<Self, String>;
}

/// Typed host parameter wrapper representing a Rils shared reference `&T`.
///
/// Dereferences the linear `VmRef` directly in place without boxing into `Value`, copying
/// `Copy` scalars or cloning `String` out of the referenced VM slot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefArg<T>(pub T);

impl<T: RilsType> RilsType for RefArg<T> {
    fn rils_type() -> Type {
        Type::Reference {
            mutable: false,
            inner: Box::new(T::rils_type()),
        }
    }
}

unsafe impl<T: FromRilsRef> FromRilsSlot for RefArg<T> {
    unsafe fn read_from_slot(
        src: *mut u8,
        layout: LayoutId,
        ctx: &mut dyn RawVmContext,
    ) -> Result<Self, String> {
        let inner = ctx
            .ref_inner_layout(layout)
            .ok_or_else(|| "expected a Rils reference layout for RefArg".to_owned())?;
        let target = unsafe { ctx.deref_vm_ref(src) }.ok_or_else(|| {
            "RefArg currently requires a linear stack or container reference".to_owned()
        })?;
        let value = unsafe { T::read_from_ref(target as *const u8, inner, ctx)? };
        Ok(RefArg(value))
    }
}

// ---------------------------------------------------------------------------
// Primitive & String implementations
// ---------------------------------------------------------------------------

impl RilsType for () {
    #[inline]
    fn rils_type() -> Type {
        Type::Unit
    }
}

unsafe impl IntoRilsSlot for () {
    #[inline]
    unsafe fn write_to_slot(
        self,
        _dst: *mut u8,
        layout: LayoutId,
        ctx: &mut dyn RawVmContext,
    ) -> Result<(), String> {
        if ctx.layout_view(layout).size != 0 {
            return Err("layout mismatch: expected unit ()".to_owned());
        }
        Ok(())
    }
}

unsafe impl FromRilsSlot for () {
    #[inline]
    unsafe fn read_from_slot(
        _src: *mut u8,
        layout: LayoutId,
        ctx: &mut dyn RawVmContext,
    ) -> Result<Self, String> {
        if ctx.layout_view(layout).size != 0 {
            return Err("layout mismatch: expected unit ()".to_owned());
        }
        Ok(())
    }
}

unsafe impl FromRilsRef for () {
    #[inline]
    unsafe fn read_from_ref(
        _target: *const u8,
        inner_layout: LayoutId,
        ctx: &mut dyn RawVmContext,
    ) -> Result<Self, String> {
        if ctx.layout_view(inner_layout).size != 0 {
            return Err("layout mismatch: expected &()".to_owned());
        }
        Ok(())
    }
}

macro_rules! impl_scalar_slot {
    ($rust_ty:ty, $rils_ty:expr, $label:literal) => {
        impl RilsType for $rust_ty {
            #[inline]
            fn rils_type() -> Type {
                $rils_ty
            }
        }

        unsafe impl IntoRilsSlot for $rust_ty {
            #[inline]
            unsafe fn write_to_slot(
                self,
                dst: *mut u8,
                layout: LayoutId,
                ctx: &mut dyn RawVmContext,
            ) -> Result<(), String> {
                let view = ctx.layout_view(layout);
                if view.size as usize != std::mem::size_of::<$rust_ty>() {
                    return Err(format!("layout size mismatch: expected {}", $label));
                }
                unsafe { ptr::write(dst.cast::<$rust_ty>(), self) };
                Ok(())
            }
        }

        unsafe impl FromRilsSlot for $rust_ty {
            #[inline]
            unsafe fn read_from_slot(
                src: *mut u8,
                layout: LayoutId,
                ctx: &mut dyn RawVmContext,
            ) -> Result<Self, String> {
                let view = ctx.layout_view(layout);
                if view.size as usize != std::mem::size_of::<$rust_ty>() {
                    return Err(format!("layout size mismatch: expected {}", $label));
                }
                Ok(unsafe { ptr::read(src.cast::<$rust_ty>()) })
            }
        }

        unsafe impl FromRilsRef for $rust_ty {
            #[inline]
            unsafe fn read_from_ref(
                target: *const u8,
                inner_layout: LayoutId,
                ctx: &mut dyn RawVmContext,
            ) -> Result<Self, String> {
                let view = ctx.layout_view(inner_layout);
                if view.size as usize != std::mem::size_of::<$rust_ty>() {
                    return Err(format!("layout size mismatch: expected &{}", $label));
                }
                Ok(unsafe { ptr::read(target.cast::<$rust_ty>()) })
            }
        }
    };
}

impl_scalar_slot!(bool, Type::Bool, "bool");
impl_scalar_slot!(char, Type::Char, "char");
impl_scalar_slot!(i8, Type::Integer(IntegerType::I8), "i8");
impl_scalar_slot!(i16, Type::Integer(IntegerType::I16), "i16");
impl_scalar_slot!(i32, Type::Integer(IntegerType::I32), "i32");
impl_scalar_slot!(i64, Type::Integer(IntegerType::I64), "i64");
impl_scalar_slot!(i128, Type::Integer(IntegerType::I128), "i128");
impl_scalar_slot!(isize, Type::Integer(IntegerType::Isize), "isize");
impl_scalar_slot!(u8, Type::Integer(IntegerType::U8), "u8");
impl_scalar_slot!(u16, Type::Integer(IntegerType::U16), "u16");
impl_scalar_slot!(u32, Type::Integer(IntegerType::U32), "u32");
impl_scalar_slot!(u64, Type::Integer(IntegerType::U64), "u64");
impl_scalar_slot!(u128, Type::Integer(IntegerType::U128), "u128");
impl_scalar_slot!(usize, Type::Integer(IntegerType::Usize), "usize");
impl_scalar_slot!(f32, Type::Float(FloatType::F32), "f32");
impl_scalar_slot!(f64, Type::Float(FloatType::F64), "f64");

impl RilsType for String {
    #[inline]
    fn rils_type() -> Type {
        Type::String
    }
}

unsafe impl IntoRilsSlot for String {
    #[inline]
    unsafe fn write_to_slot(
        self,
        dst: *mut u8,
        layout: LayoutId,
        ctx: &mut dyn RawVmContext,
    ) -> Result<(), String> {
        let view = ctx.layout_view(layout);
        if view.size as usize != std::mem::size_of::<VmString>() {
            return Err("layout size mismatch: expected string".to_owned());
        }
        unsafe { ptr::write(dst.cast::<VmString>(), VmString::from_owned(self)) };
        Ok(())
    }
}

unsafe impl FromRilsSlot for String {
    #[inline]
    unsafe fn read_from_slot(
        src: *mut u8,
        layout: LayoutId,
        ctx: &mut dyn RawVmContext,
    ) -> Result<Self, String> {
        let view = ctx.layout_view(layout);
        if view.size as usize != std::mem::size_of::<VmString>() {
            return Err("layout size mismatch: expected string".to_owned());
        }
        Ok(unsafe { ptr::read(src.cast::<VmString>()) }.into_string())
    }
}

unsafe impl FromRilsRef for String {
    #[inline]
    unsafe fn read_from_ref(
        target: *const u8,
        inner_layout: LayoutId,
        ctx: &mut dyn RawVmContext,
    ) -> Result<Self, String> {
        let view = ctx.layout_view(inner_layout);
        if view.size as usize != std::mem::size_of::<VmString>() {
            return Err("layout size mismatch: expected &string".to_owned());
        }
        Ok(unsafe { &*target.cast::<VmString>() }.as_str().to_owned())
    }
}

impl RilsType for &str {
    #[inline]
    fn rils_type() -> Type {
        Type::str_ref()
    }
}

unsafe impl IntoRilsSlot for &str {
    #[inline]
    unsafe fn write_to_slot(
        self,
        dst: *mut u8,
        layout: LayoutId,
        ctx: &mut dyn RawVmContext,
    ) -> Result<(), String> {
        unsafe { ctx.write_str_ref_slot(self, dst, layout) }.map_err(|err| err.message)
    }
}

/// Strongly-typed host parameter / return wrapper representing a Rils `&str` slice.
///
/// Maps directly to Rils `&str` (`VmStrRef`) in `BytecodeHost::register_typed*` and
/// `TypedFn<Args, RefStr>` without boxing into `rils_execution::Value`.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RefStr(pub String);

impl RefStr {
    #[inline]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    #[inline]
    pub fn into_string(self) -> String {
        self.0
    }
}

impl std::ops::Deref for RefStr {
    type Target = str;

    #[inline]
    fn deref(&self) -> &str {
        self.0.as_str()
    }
}

impl AsRef<str> for RefStr {
    #[inline]
    fn as_ref(&self) -> &str {
        self.0.as_str()
    }
}

impl std::fmt::Display for RefStr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl RilsType for RefStr {
    #[inline]
    fn rils_type() -> Type {
        Type::str_ref()
    }
}

unsafe impl FromRilsSlot for RefStr {
    #[inline]
    unsafe fn read_from_slot(
        src: *mut u8,
        layout: LayoutId,
        ctx: &mut dyn RawVmContext,
    ) -> Result<Self, String> {
        let text = unsafe { ctx.read_str_ref_slot(src as *const u8, layout) }
            .map_err(|err| err.message)?;
        Ok(RefStr(text))
    }
}

unsafe impl FromRilsRef for RefStr {
    #[inline]
    unsafe fn read_from_ref(
        target: *const u8,
        inner_layout: LayoutId,
        ctx: &mut dyn RawVmContext,
    ) -> Result<Self, String> {
        let text =
            unsafe { ctx.read_str_ref_slot(target, inner_layout) }.map_err(|err| err.message)?;
        Ok(RefStr(text))
    }
}

// ---------------------------------------------------------------------------
// Option<T>, Result<T, E>, Tuples, Vec<T>, and dynamic RilsValue
// ---------------------------------------------------------------------------

impl<T: RilsType> RilsType for Option<T> {
    fn rils_type() -> Type {
        Type::Option(Box::new(T::rils_type()))
    }
}

unsafe impl<T: IntoRilsSlot> IntoRilsSlot for Option<T> {
    unsafe fn write_to_slot(
        self,
        dst: *mut u8,
        layout: LayoutId,
        ctx: &mut dyn RawVmContext,
    ) -> Result<(), String> {
        let (item_layout, item_offset) = ctx
            .option_layout(layout)
            .ok_or_else(|| "layout mismatch: expected Option<T>".to_owned())?;
        match self {
            None => {
                unsafe { *dst = 0u8 };
                Ok(())
            }
            Some(value) => {
                unsafe { value.write_to_slot(dst.add(item_offset as usize), item_layout, ctx)? };
                unsafe { *dst = 1u8 };
                Ok(())
            }
        }
    }
}

unsafe impl<T: FromRilsSlot> FromRilsSlot for Option<T> {
    unsafe fn read_from_slot(
        src: *mut u8,
        layout: LayoutId,
        ctx: &mut dyn RawVmContext,
    ) -> Result<Self, String> {
        let (item_layout, item_offset) = ctx
            .option_layout(layout)
            .ok_or_else(|| "layout mismatch: expected Option<T>".to_owned())?;
        let tag = unsafe { *src };
        match tag {
            0 => Ok(None),
            1 => {
                let item =
                    unsafe { T::read_from_slot(src.add(item_offset as usize), item_layout, ctx)? };
                Ok(Some(item))
            }
            _ => Err(format!("invalid Option discriminant `{tag}`")),
        }
    }
}

unsafe impl<T: FromRilsRef> FromRilsRef for Option<T> {
    unsafe fn read_from_ref(
        target: *const u8,
        inner_layout: LayoutId,
        ctx: &mut dyn RawVmContext,
    ) -> Result<Self, String> {
        let (item_layout, item_offset) = ctx
            .option_layout(inner_layout)
            .ok_or_else(|| "layout mismatch: expected &Option<T>".to_owned())?;
        let tag = unsafe { *target };
        match tag {
            0 => Ok(None),
            1 => {
                let item = unsafe {
                    T::read_from_ref(target.add(item_offset as usize), item_layout, ctx)?
                };
                Ok(Some(item))
            }
            _ => Err(format!("invalid Option discriminant `{tag}`")),
        }
    }
}

impl<T: RilsType, E: RilsType> RilsType for Result<T, E> {
    fn rils_type() -> Type {
        Type::Result(Box::new(T::rils_type()), Box::new(E::rils_type()))
    }
}

unsafe impl<T: IntoRilsSlot, E: IntoRilsSlot> IntoRilsSlot for Result<T, E> {
    unsafe fn write_to_slot(
        self,
        dst: *mut u8,
        layout: LayoutId,
        ctx: &mut dyn RawVmContext,
    ) -> Result<(), String> {
        let (ok_layout, err_layout, payload_offset) = ctx
            .result_layout(layout)
            .ok_or_else(|| "layout mismatch: expected Result<T, E>".to_owned())?;
        let payload = unsafe { dst.add(payload_offset as usize) };
        match self {
            Ok(val) => {
                unsafe { val.write_to_slot(payload, ok_layout, ctx)? };
                unsafe { ptr::write(dst.cast::<u32>(), 0u32) };
                Ok(())
            }
            Err(err) => {
                unsafe { err.write_to_slot(payload, err_layout, ctx)? };
                unsafe { ptr::write(dst.cast::<u32>(), 1u32) };
                Ok(())
            }
        }
    }
}

unsafe impl<T: FromRilsSlot, E: FromRilsSlot> FromRilsSlot for Result<T, E> {
    unsafe fn read_from_slot(
        src: *mut u8,
        layout: LayoutId,
        ctx: &mut dyn RawVmContext,
    ) -> Result<Self, String> {
        let (ok_layout, err_layout, payload_offset) = ctx
            .result_layout(layout)
            .ok_or_else(|| "layout mismatch: expected Result<T, E>".to_owned())?;
        let tag = unsafe { ptr::read(src.cast::<u32>()) };
        let payload = unsafe { src.add(payload_offset as usize) };
        match tag {
            0 => Ok(Ok(unsafe { T::read_from_slot(payload, ok_layout, ctx)? })),
            1 => Ok(Err(unsafe { E::read_from_slot(payload, err_layout, ctx)? })),
            _ => Err(format!("invalid Result discriminant `{tag}`")),
        }
    }
}

unsafe impl<T: FromRilsRef, E: FromRilsRef> FromRilsRef for Result<T, E> {
    unsafe fn read_from_ref(
        target: *const u8,
        inner_layout: LayoutId,
        ctx: &mut dyn RawVmContext,
    ) -> Result<Self, String> {
        let (ok_layout, err_layout, payload_offset) = ctx
            .result_layout(inner_layout)
            .ok_or_else(|| "layout mismatch: expected &Result<T, E>".to_owned())?;
        let tag = unsafe { ptr::read(target.cast::<u32>()) };
        let payload = unsafe { target.add(payload_offset as usize) };
        match tag {
            0 => Ok(Ok(unsafe { T::read_from_ref(payload, ok_layout, ctx)? })),
            1 => Ok(Err(unsafe { E::read_from_ref(payload, err_layout, ctx)? })),
            _ => Err(format!("invalid Result discriminant `{tag}`")),
        }
    }
}

macro_rules! impl_tuple_slot {
    ($(($idx:tt, $T:ident, $v:ident)),+ $(,)?) => {
        impl<$($T: RilsType),+> RilsType for ($($T,)+) {
            fn rils_type() -> Type {
                Type::Tuple(vec![$($T::rils_type()),+])
            }
        }

        unsafe impl<$($T: IntoRilsSlot),+> IntoRilsSlot for ($($T,)+) {
            unsafe fn write_to_slot(
                self,
                dst: *mut u8,
                layout: LayoutId,
                ctx: &mut dyn RawVmContext,
            ) -> Result<(), String> {
                let mut written = [(LayoutId(0), 0u32); 4];
                let mut written_len = 0usize;
                $(
                    let Some((f_layout, f_off)) = ctx.tuple_field_layout(layout, $idx) else {
                        for &(wl, wo) in written[..written_len].iter().rev() {
                            unsafe { ctx.drop_slot_in_place(dst.add(wo as usize), wl) };
                        }
                        return Err(format!("layout mismatch: missing tuple field {}", $idx));
                    };
                    if let Err(err) = unsafe { self.$idx.write_to_slot(dst.add(f_off as usize), f_layout, ctx) } {
                        for &(wl, wo) in written[..written_len].iter().rev() {
                            unsafe { ctx.drop_slot_in_place(dst.add(wo as usize), wl) };
                        }
                        return Err(err);
                    }
                    written[written_len] = (f_layout, f_off);
                    written_len += 1;
                )+
                let _ = (&written, written_len);
                Ok(())
            }
        }

        unsafe impl<$($T: FromRilsSlot),+> FromRilsSlot for ($($T,)+) {
            unsafe fn read_from_slot(
                src: *mut u8,
                layout: LayoutId,
                ctx: &mut dyn RawVmContext,
            ) -> Result<Self, String> {
                let field_meta = [$(
                    ctx.tuple_field_layout(layout, $idx)
                        .ok_or_else(|| format!("layout mismatch: missing tuple field {}", $idx))?
                ),+];
                let mut next_unread = 0usize;
                $(
                    let (f_layout, f_off) = field_meta[$idx];
                    let $v = match unsafe { $T::read_from_slot(src.add(f_off as usize), f_layout, ctx) } {
                        Ok(val) => {
                            next_unread = $idx + 1;
                            val
                        }
                        Err(err) => {
                            for &(rem_layout, rem_off) in &field_meta[next_unread + 1..] {
                                unsafe { ctx.drop_slot_in_place(src.add(rem_off as usize), rem_layout) };
                            }
                            return Err(err);
                        }
                    };
                )+
                let _ = next_unread;
                Ok(($($v,)+))
            }
        }

        unsafe impl<$($T: FromRilsRef),+> FromRilsRef for ($($T,)+) {
            unsafe fn read_from_ref(
                target: *const u8,
                inner_layout: LayoutId,
                ctx: &mut dyn RawVmContext,
            ) -> Result<Self, String> {
                $(
                    let (f_layout, f_off) = ctx
                        .tuple_field_layout(inner_layout, $idx)
                        .ok_or_else(|| format!("layout mismatch: missing tuple field {}", $idx))?;
                    let $v = unsafe { $T::read_from_ref(target.add(f_off as usize), f_layout, ctx)? };
                )+
                Ok(($($v,)+))
            }
        }
    };
}

impl_tuple_slot!((0, A, a), (1, B, b));
impl_tuple_slot!((0, A, a), (1, B, b), (2, C, c));
impl_tuple_slot!((0, A, a), (1, B, b), (2, C, c), (3, D, d));

impl<T: RilsType> RilsType for Vec<T> {
    fn rils_type() -> Type {
        Type::Named {
            name: "Vec".to_owned(),
            arguments: vec![T::rils_type()],
        }
    }
}

unsafe impl<T: IntoRilsSlot> IntoRilsSlot for Vec<T> {
    unsafe fn write_to_slot(
        self,
        dst: *mut u8,
        layout: LayoutId,
        ctx: &mut dyn RawVmContext,
    ) -> Result<(), String> {
        let elem_layout = ctx
            .vec_elem_layout(layout)
            .ok_or_else(|| "layout mismatch: expected Vec<T>".to_owned())?;
        let len = self.len();
        let mut iter = self.into_iter();
        unsafe {
            ctx.init_vec_slot(dst, layout, len, &mut |_idx, elem_dst, inner_ctx| {
                let item = iter
                    .next()
                    .ok_or_else(|| "Vec length changed during slot write".to_owned())?;
                item.write_to_slot(elem_dst, elem_layout, inner_ctx)
            })
        }
        .map_err(|err| err.message)
    }
}

unsafe impl<T: FromRilsSlot> FromRilsSlot for Vec<T> {
    unsafe fn read_from_slot(
        src: *mut u8,
        layout: LayoutId,
        ctx: &mut dyn RawVmContext,
    ) -> Result<Self, String> {
        let elem_layout = ctx
            .vec_elem_layout(layout)
            .ok_or_else(|| "layout mismatch: expected Vec<T>".to_owned())?;
        let mut out = Vec::new();
        unsafe {
            ctx.take_vec_slot(src, layout, &mut |elem_src, inner_ctx| {
                out.push(T::read_from_slot(elem_src, elem_layout, inner_ctx)?);
                Ok(())
            })
        }
        .map_err(|err| err.message)?;
        Ok(out)
    }
}

unsafe impl<T: FromRilsRef> FromRilsRef for Vec<T> {
    unsafe fn read_from_ref(
        target: *const u8,
        inner_layout: LayoutId,
        ctx: &mut dyn RawVmContext,
    ) -> Result<Self, String> {
        let elem_layout = ctx
            .vec_elem_layout(inner_layout)
            .ok_or_else(|| "layout mismatch: expected &Vec<T>".to_owned())?;
        let mut out = Vec::new();
        unsafe {
            ctx.read_vec_ref_slot(target, inner_layout, &mut |elem_src, inner_ctx| {
                out.push(T::read_from_ref(elem_src, elem_layout, inner_ctx)?);
                Ok(())
            })
        }
        .map_err(|err| err.message)?;
        Ok(out)
    }
}

impl<T: RilsType, const N: usize> RilsType for [T; N] {
    fn rils_type() -> Type {
        Type::Array {
            element: Box::new(T::rils_type()),
            length: N,
        }
    }
}

unsafe impl<T: IntoRilsSlot, const N: usize> IntoRilsSlot for [T; N] {
    unsafe fn write_to_slot(
        self,
        dst: *mut u8,
        layout: LayoutId,
        ctx: &mut dyn RawVmContext,
    ) -> Result<(), String> {
        let Some((elem_layout, length, stride)) = ctx.array_layout(layout) else {
            return Err(format!("layout mismatch: expected fixed array [T; {N}]"));
        };
        if length != N {
            return Err(format!(
                "layout mismatch: expected array of length {N}, found {length}"
            ));
        }
        let stride = stride as usize;
        for (i, item) in self.into_iter().enumerate() {
            if let Err(err) = unsafe { item.write_to_slot(dst.add(i * stride), elem_layout, ctx) } {
                for j in (0..i).rev() {
                    unsafe { ctx.drop_slot_in_place(dst.add(j * stride), elem_layout) };
                }
                return Err(err);
            }
        }
        Ok(())
    }
}

unsafe impl<T: FromRilsSlot, const N: usize> FromRilsSlot for [T; N] {
    unsafe fn read_from_slot(
        src: *mut u8,
        layout: LayoutId,
        ctx: &mut dyn RawVmContext,
    ) -> Result<Self, String> {
        let Some((elem_layout, length, stride)) = ctx.array_layout(layout) else {
            unsafe { ctx.drop_slot_in_place(src, layout) };
            return Err(format!("layout mismatch: expected fixed array [T; {N}]"));
        };
        if length != N {
            unsafe { ctx.drop_slot_in_place(src, layout) };
            return Err(format!(
                "layout mismatch: expected array of length {N}, found {length}"
            ));
        }
        let stride = stride as usize;
        let mut out = Vec::with_capacity(N);
        for i in 0..N {
            match unsafe { T::read_from_slot(src.add(i * stride), elem_layout, ctx) } {
                Ok(val) => out.push(val),
                Err(err) => {
                    for j in (i + 1)..N {
                        unsafe { ctx.drop_slot_in_place(src.add(j * stride), elem_layout) };
                    }
                    return Err(err);
                }
            }
        }
        out.try_into()
            .map_err(|_| format!("internal error converting Vec into [T; {N}]"))
    }
}

unsafe impl<T: FromRilsRef, const N: usize> FromRilsRef for [T; N] {
    unsafe fn read_from_ref(
        target: *const u8,
        inner_layout: LayoutId,
        ctx: &mut dyn RawVmContext,
    ) -> Result<Self, String> {
        let Some((elem_layout, length, stride)) = ctx.array_layout(inner_layout) else {
            return Err(format!("layout mismatch: expected fixed array &[T; {N}]"));
        };
        if length != N {
            return Err(format!(
                "layout mismatch: expected array of length {N}, found {length}"
            ));
        }
        let stride = stride as usize;
        let mut out = Vec::with_capacity(N);
        for i in 0..N {
            out.push(unsafe { T::read_from_ref(target.add(i * stride), elem_layout, ctx)? });
        }
        out.try_into()
            .map_err(|_| format!("internal error converting Vec into [T; {N}]"))
    }
}

impl RilsType for RilsValue {
    #[inline]
    fn rils_type() -> Type {
        Type::Unknown
    }
}

unsafe impl IntoRilsSlot for RilsValue {
    unsafe fn write_to_slot(
        self,
        dst: *mut u8,
        layout: LayoutId,
        ctx: &mut dyn RawVmContext,
    ) -> Result<(), String> {
        let val: Value = self.into_inner_value();
        unsafe { ctx.write_opaque_value(Box::new(val), dst, layout) }.map_err(|err| err.message)
    }
}

unsafe impl FromRilsSlot for RilsValue {
    unsafe fn read_from_slot(
        src: *mut u8,
        layout: LayoutId,
        ctx: &mut dyn RawVmContext,
    ) -> Result<Self, String> {
        let boxed = unsafe { ctx.take_opaque_value(src, layout) }.map_err(|err| err.message)?;
        let val = boxed
            .downcast::<Value>()
            .map_err(|_| "opaque slot bridge returned unexpected Rust type".to_owned())?;
        Ok(RilsValue::new(*val))
    }
}
