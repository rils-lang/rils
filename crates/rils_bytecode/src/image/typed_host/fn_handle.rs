//! Pre-validated, zero-`Value` typed function handles (`TypedFn<Args, Ret>`) for `VmInstance`.

use std::{
    alloc::{Layout, alloc, dealloc},
    marker::PhantomData,
    ptr,
    rc::Rc,
};

use rils_native::{LayoutId, RawVmContext};

use crate::{
    image::{
        BytecodeError, LinkedBytecode, LocalStorageKind, Span, VirtualMachine, VmInstance,
        borrow::CaptureCell,
        instance::LinkedBytecodeInner,
        raw_native::VmRawContext,
        raw_ops,
        vm::{CallFrame, ReturnAction},
    },
    types::Type,
};

use super::{
    slots::{FromRilsSlot, IntoRilsSlot},
    typed_type_matches,
};

/// Maximum arity supported by inline zero-allocation [`TypedFn`] and [`RilsArgs`] tuples.
pub const MAX_TYPED_ARGS: usize = 8;

/// Tuple of strongly-typed arguments accepted by [`TypedFn::call`].
///
/// Implemented for `()`, `(A,)`, `(A, B)`, ..., up to 8 arguments. Using Rust tuples avoids any
/// ambiguity between a multi-parameter Rils function `(i32, i32)` and a single-parameter Rils
/// function taking a 2-tuple `((i32, i32),)`.
pub trait RilsArgs {
    /// Number of parameters represented by this tuple.
    const ARITY: usize;

    /// Returns the expected Rils [`Type`] for each parameter position.
    fn param_types() -> Vec<Type>;

    /// Writes every argument in order into `dsts[i]` (`layouts[i]`), invoking `on_init(i)`
    /// immediately after argument `i` has been fully initialized so unwind cleanup drops only
    /// initialized parameters on error.
    ///
    /// # Safety
    /// `dsts.len() == Self::ARITY`, `layouts.len() == Self::ARITY`, and each `dsts[i]` points to
    /// properly aligned uninitialized storage sized for `layouts[i]`.
    unsafe fn write_into_slots(
        self,
        dsts: &[*mut u8],
        layouts: &[LayoutId],
        ctx: &mut dyn RawVmContext,
        on_init: &mut dyn FnMut(usize),
    ) -> Result<(), String>;
}

impl RilsArgs for () {
    const ARITY: usize = 0;

    fn param_types() -> Vec<Type> {
        Vec::new()
    }

    #[inline]
    unsafe fn write_into_slots(
        self,
        _dsts: &[*mut u8],
        _layouts: &[LayoutId],
        _ctx: &mut dyn RawVmContext,
        _on_init: &mut dyn FnMut(usize),
    ) -> Result<(), String> {
        Ok(())
    }
}

macro_rules! impl_rils_args {
    ($arity:expr; $(($idx:tt, $T:ident)),+ $(,)?) => {
        impl<$($T: IntoRilsSlot),+> RilsArgs for ($($T,)+) {
            const ARITY: usize = $arity;

            fn param_types() -> Vec<Type> {
                vec![$($T::rils_type()),+]
            }

            #[inline]
            unsafe fn write_into_slots(
                self,
                dsts: &[*mut u8],
                layouts: &[LayoutId],
                ctx: &mut dyn RawVmContext,
                on_init: &mut dyn FnMut(usize),
            ) -> Result<(), String> {
                $(
                    unsafe { self.$idx.write_to_slot(dsts[$idx], layouts[$idx], ctx)? };
                    on_init($idx);
                )+
                Ok(())
            }
        }
    };
}

impl_rils_args!(1; (0, A0));
impl_rils_args!(2; (0, A0), (1, A1));
impl_rils_args!(3; (0, A0), (1, A1), (2, A2));
impl_rils_args!(4; (0, A0), (1, A1), (2, A2), (3, A3));
impl_rils_args!(5; (0, A0), (1, A1), (2, A2), (3, A3), (4, A4));
impl_rils_args!(6; (0, A0), (1, A1), (2, A2), (3, A3), (4, A4), (5, A5));
impl_rils_args!(7; (0, A0), (1, A1), (2, A2), (3, A3), (4, A4), (5, A5), (6, A6));
impl_rils_args!(8; (0, A0), (1, A1), (2, A2), (3, A3), (4, A4), (5, A5), (6, A6), (7, A7));

/// Pre-validated handle to an exported Rils bytecode function with strongly-typed Rust arguments
/// and return value.
///
/// The function index, parameter types, return type, and target-platform [`LayoutId`]s are
/// verified once at lookup time (`LinkedBytecode::typed_fn` / `VmInstance::typed_fn`). Subsequent
/// calls via [`TypedFn::call`] write arguments directly into the linear `VmStack` frame and read
/// the return value directly from raw bytes with zero `Value` boxing.
pub struct TypedFn<Args: RilsArgs, Ret: FromRilsSlot> {
    linked_id: u64,
    fn_id: u32,
    param_layouts: [LayoutId; MAX_TYPED_ARGS],
    param_count: u8,
    return_layout: LayoutId,
    _marker: PhantomData<fn(Args) -> Ret>,
}

impl<Args: RilsArgs, Ret: FromRilsSlot> Clone for TypedFn<Args, Ret> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<Args: RilsArgs, Ret: FromRilsSlot> Copy for TypedFn<Args, Ret> {}

impl<Args: RilsArgs, Ret: FromRilsSlot> std::fmt::Debug for TypedFn<Args, Ret> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TypedFn")
            .field("linked_id", &self.linked_id)
            .field("fn_id", &self.fn_id)
            .field("param_count", &self.param_count)
            .field("return_layout", &self.return_layout)
            .finish()
    }
}

/// Scratch storage for a return value: uses a 128-byte 16-byte-aligned stack buffer on the
/// fast path (zero heap allocation) and falls back to a heap allocation for larger/over-aligned
/// return layouts.
struct ReturnScratch {
    inline: [u128; 8],
    heap: Option<(*mut u8, Layout)>,
}

impl ReturnScratch {
    #[inline]
    fn new(size: usize, align: usize) -> Result<Self, String> {
        let align = align.max(1);
        if size <= std::mem::size_of::<[u128; 8]>() && align <= std::mem::align_of::<[u128; 8]>() {
            Ok(Self {
                inline: [0u128; 8],
                heap: None,
            })
        } else {
            let alloc_size = size.max(align);
            let layout = Layout::from_size_align(alloc_size, align)
                .map_err(|_| "invalid return scratch layout".to_owned())?;
            let ptr = unsafe { alloc(layout) };
            if ptr.is_null() {
                return Err("failed to allocate return scratch buffer".to_owned());
            }
            Ok(Self {
                inline: [0u128; 8],
                heap: Some((ptr, layout)),
            })
        }
    }

    #[inline]
    fn as_mut_ptr(&mut self) -> *mut u8 {
        match self.heap {
            Some((ptr, _)) => ptr,
            None => self.inline.as_mut_ptr().cast::<u8>(),
        }
    }
}

impl Drop for ReturnScratch {
    fn drop(&mut self) {
        if let Some((ptr, layout)) = self.heap {
            unsafe { dealloc(ptr, layout) };
        }
    }
}

pub(in crate::image) fn resolve_typed_fn<Args: RilsArgs, Ret: FromRilsSlot>(
    linked: &LinkedBytecodeInner,
    name: &str,
) -> Result<TypedFn<Args, Ret>, BytecodeError> {
    if Args::ARITY > MAX_TYPED_ARGS {
        return Err(BytecodeError::new(
            format!(
                "typed_fn supports at most {MAX_TYPED_ARGS} parameters, requested {}",
                Args::ARITY
            ),
            Span::default(),
        ));
    }
    let handle = linked.function_handle(name)?;
    let fn_idx = handle.function;
    let callee = &linked.module.functions[fn_idx];
    if callee.parameter_count != Args::ARITY {
        return Err(BytecodeError::new(
            format!(
                "function `{name}` expects {} parameters, but TypedFn requested {}",
                callee.parameter_count,
                Args::ARITY
            ),
            callee.span,
        ));
    }
    let expected_params = Args::param_types();
    let mut param_layouts = [LayoutId(0); MAX_TYPED_ARGS];
    for (i, (expected, actual)) in expected_params
        .iter()
        .zip(callee.parameter_types.iter())
        .enumerate()
    {
        if !typed_type_matches(expected, actual) {
            return Err(BytecodeError::new(
                format!(
                    "function `{name}` parameter {i} has type `{actual}`, incompatible with `{expected}`"
                ),
                callee.span,
            ));
        }
        param_layouts[i] = linked.layout_table.layout_id(actual).ok_or_else(|| {
            BytecodeError::new(
                format!("missing VM layout for parameter {i} type `{actual}` of `{name}`"),
                callee.span,
            )
        })?;
    }
    let expected_ret = Ret::rils_type();
    if !typed_type_matches(&expected_ret, &callee.return_type) {
        return Err(BytecodeError::new(
            format!(
                "function `{name}` returns `{}`, incompatible with `{expected_ret}`",
                callee.return_type
            ),
            callee.span,
        ));
    }
    let return_layout = linked
        .layout_table
        .layout_id(&callee.return_type)
        .ok_or_else(|| {
            BytecodeError::new(
                format!(
                    "missing VM layout for return type `{}` of `{name}`",
                    callee.return_type
                ),
                callee.span,
            )
        })?;

    Ok(TypedFn {
        linked_id: linked.id,
        fn_id: fn_idx as u32,
        param_layouts,
        param_count: Args::ARITY as u8,
        return_layout,
        _marker: PhantomData,
    })
}

impl<Args: RilsArgs, Ret: FromRilsSlot> TypedFn<Args, Ret> {
    /// Returns the numeric function index within the owning [`LinkedBytecode`], suitable for
    /// re-entrant [`rils_native::RawVmContext::call_fn_reentrant`] invocations.
    #[inline]
    pub fn raw_id(&self) -> u32 {
        self.fn_id
    }

    /// Invokes this pre-validated Rils function directly on `vm`'s linear stack without boxing
    /// arguments or return value into `Value`.
    pub fn call(&self, vm: &mut VmInstance, args: Args) -> Result<Ret, BytecodeError> {
        if self.linked_id != vm.linked.id {
            return Err(BytecodeError::new(
                "typed function handle belongs to a different linked bytecode module",
                Span::default(),
            ));
        }
        let fn_idx = self.fn_id as usize;
        let span = vm.linked.module.functions[fn_idx].span;
        let ret_vm_layout = vm.linked.layout_table.get(self.return_layout);
        let mut scratch = ReturnScratch::new(
            ret_vm_layout.size as usize,
            usize::from(ret_vm_layout.align),
        )
        .map_err(|msg| BytecodeError::new(msg, span))?;
        let dst_ptr = scratch.as_mut_ptr();

        let linked = Rc::clone(&vm.linked);
        let mut exec = VirtualMachine::from_linked(&linked, &mut vm.state);
        exec.state.steps = 0;
        exec.state.root_is_module_entry = false;
        exec.unwind_to(0);

        let (callee_base, mark, depth) = exec.alloc_and_init_frame(fn_idx, span)?;
        exec.state.frames.push(CallFrame {
            function: self.fn_id,
            pc: 0,
            base: callee_base,
            mark,
            depth,
            return_action: ReturnAction::RawSlot { dst_ptr },
        });

        let callee_raw = callee_base.as_ptr();
        let flags_ptr = callee_raw.cast::<u64>();
        let callee_plan = &linked.frame_plans[fn_idx];
        let param_count = self.param_count as usize;

        enum InitTarget {
            None,
            Inline {
                bit_start: u16,
                bit_len: u16,
            },
            Captured {
                cell_ptr: *const CaptureCell,
                drop_bits: u16,
            },
        }
        let mut param_dsts = [ptr::null_mut::<u8>(); MAX_TYPED_ARGS];
        let mut init_targets: [InitTarget; MAX_TYPED_ARGS] = [
            InitTarget::None,
            InitTarget::None,
            InitTarget::None,
            InitTarget::None,
            InitTarget::None,
            InitTarget::None,
            InitTarget::None,
            InitTarget::None,
        ];

        for i in 0..param_count {
            let local_slot = callee_plan.local_slots[callee_plan.capture_count + i];
            let slot_ptr = unsafe { callee_raw.add(local_slot.byte_offset as usize) };
            match local_slot.storage_kind {
                LocalStorageKind::Inline => {
                    param_dsts[i] = slot_ptr;
                    init_targets[i] = InitTarget::Inline {
                        bit_start: local_slot.drop_bit_start,
                        bit_len: local_slot.drop_bit_len,
                    };
                }
                LocalStorageKind::Captured => {
                    let cell = match CaptureCell::new_uninitialized(
                        local_slot.layout_id,
                        Rc::clone(&linked.layout_table),
                        true,
                        depth,
                        span,
                    ) {
                        Ok(c) => c,
                        Err(err) => {
                            exec.pop_and_drop_frame();
                            return Err(err);
                        }
                    };
                    let data_ptr = cell.data.as_ptr();
                    let cell_ptr = Rc::as_ptr(&cell);
                    let drop_bits = linked.layout_table.get(local_slot.layout_id).drop_bits;
                    // Store the uninitialized CaptureCell into the frame immediately and mark
                    // its frame slot bit so `pop_and_drop_frame` releases the Rc on unwind;
                    // `cell.initialized` remains false until `on_init(i)` runs.
                    unsafe {
                        ptr::write(slot_ptr.cast::<Rc<CaptureCell>>(), cell);
                        raw_ops::bit_set(flags_ptr, local_slot.drop_bit_start);
                    }
                    param_dsts[i] = data_ptr;
                    init_targets[i] = InitTarget::Captured {
                        cell_ptr,
                        drop_bits,
                    };
                }
                LocalStorageKind::ModuleSlot => {
                    unreachable!("function parameters never use ModuleSlot storage");
                }
            }
        }

        let write_result = {
            let mut ctx = VmRawContext {
                vm: &mut exec,
                span,
            };
            let mut on_init = |i: usize| match init_targets[i] {
                InitTarget::None => {}
                InitTarget::Inline { bit_start, bit_len } => {
                    if bit_len > 0 {
                        unsafe { raw_ops::bits_set_range(flags_ptr, bit_start, bit_len) };
                    }
                }
                InitTarget::Captured {
                    cell_ptr,
                    drop_bits,
                } => unsafe {
                    let cell = &*cell_ptr;
                    if drop_bits > 0 {
                        raw_ops::bits_set_range(cell.drop_flags_ptr(), 0, drop_bits);
                    }
                    cell.initialized.set(true);
                },
            };
            unsafe {
                args.write_into_slots(
                    &param_dsts[..param_count],
                    &self.param_layouts[..param_count],
                    &mut ctx,
                    &mut on_init,
                )
            }
        };
        if let Err(msg) = write_result {
            exec.pop_and_drop_frame();
            return Err(BytecodeError::new(msg, span));
        }

        exec.run_until_depth_raw(0)?;

        let mut ctx = VmRawContext {
            vm: &mut exec,
            span,
        };
        let result = unsafe { Ret::read_from_slot(dst_ptr, self.return_layout, &mut ctx) }
            .map_err(|msg| BytecodeError::new(msg, span));
        if matches!(
            linked.layout_table.get(self.return_layout).kind,
            crate::image::VmLayoutKind::StrRef
        ) {
            unsafe {
                raw_ops::drop_fully_initialized(dst_ptr, self.return_layout, &linked.layout_table);
            }
        }
        result
    }
}

impl LinkedBytecode {
    /// Resolves and type-checks an exported function once into a zero-`Value` [`TypedFn`].
    pub fn typed_fn<Args: RilsArgs, Ret: FromRilsSlot>(
        &self,
        name: &str,
    ) -> Result<TypedFn<Args, Ret>, BytecodeError> {
        resolve_typed_fn(&self.inner, name)
    }
}

impl VmInstance {
    /// Resolves and type-checks an exported function once into a zero-`Value` [`TypedFn`].
    pub fn typed_fn<Args: RilsArgs, Ret: FromRilsSlot>(
        &self,
        name: &str,
    ) -> Result<TypedFn<Args, Ret>, BytecodeError> {
        resolve_typed_fn(&self.linked, name)
    }

    /// Invokes an exported function dynamically using opaque [`rils_execution::RilsValue`]
    /// arguments and returning a [`rils_execution::RilsValue`].
    pub fn call_dynamic(
        &mut self,
        name: &str,
        args: &[rils_execution::RilsValue],
    ) -> Result<rils_execution::RilsValue, BytecodeError> {
        let values = args
            .iter()
            .map(|arg| arg.as_inner_value().clone())
            .collect();
        self.call(name, values)
    }
}
