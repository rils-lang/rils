//! Linked bytecode images and reusable VM execution instances.

use std::{
    cell::{OnceCell, RefCell},
    collections::HashMap,
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
};

use rils_execution::value::storage::BoundConstructor;
use rils_native::LayoutId;

use crate::ExecutionLimits;

use super::{
    BytecodeError, BytecodeHost, BytecodeModule, FramePlan, LayoutTable, RuntimeType, Span,
    StorageSlot, Value, VirtualMachine, host, trait_name_matches, vm, vm_op::CompiledFunction,
};

static NEXT_LINKED_ID: AtomicU64 = AtomicU64::new(1);

/// Verified, host-linked bytecode ready to instantiate into reusable [`VmInstance`]s.
///
/// Cloning a `LinkedBytecode` is cheap (`Rc` reference count bump) and shares the
/// verified module, resolved host bindings, and type declarations across instances.
#[derive(Clone)]
pub struct LinkedBytecode {
    pub(super) inner: Rc<LinkedBytecodeInner>,
}

pub(super) struct LinkedBytecodeInner {
    pub(super) id: u64,
    pub(super) module: BytecodeModule,
    pub(super) linked_types: Option<Box<[RuntimeType]>>,
    pub(super) imports: Box<[host::HostBinding]>,
    pub(super) host_value_formatter: Option<Rc<crate::HostValueFormatter>>,
    pub(super) native_context: Rc<crate::runtime_builtins::NativeOwnedContext>,
    pub(super) layout_table: Rc<LayoutTable>,
    pub(super) record_constructors: Box<[OnceCell<Rc<BoundConstructor>>]>,
    pub(super) variant_constructors: RefCell<HashMap<(LayoutId, usize), Rc<BoundConstructor>>>,
    pub(super) frame_plans: Box<[FramePlan]>,
    pub(super) compiled_functions: Box<[CompiledFunction]>,
    pub(super) native_ref_param_masks: Box<[u64]>,
    pub(super) exported_functions: HashMap<String, usize>,
    pub(super) default_implementations: HashMap<String, usize>,
}

impl LinkedBytecodeInner {
    #[inline]
    pub(super) fn linked_types(&self) -> &[RuntimeType] {
        self.linked_types
            .as_deref()
            .unwrap_or(self.module.types.as_slice())
    }

    pub(super) fn function_handle(&self, name: &str) -> Result<FunctionHandle, BytecodeError> {
        let &function = self.exported_functions.get(name).ok_or_else(|| {
            BytecodeError::new(
                format!("unknown exported function `{name}`"),
                Span::default(),
            )
        })?;
        if function == self.module.entry {
            return Err(BytecodeError::new(
                "the module entry point cannot be called by name",
                Span::default(),
            ));
        }
        let callee = &self.module.functions[function];
        if callee.capture_count != 0 {
            return Err(BytecodeError::new(
                format!("function `{}` requires a closure environment", callee.name),
                callee.span,
            ));
        }
        Ok(FunctionHandle {
            linked_id: self.id,
            function,
        })
    }
}

/// Pre-resolved handle to an exported function inside a specific [`LinkedBytecode`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FunctionHandle {
    pub(super) linked_id: u64,
    pub(super) function: usize,
}

impl FunctionHandle {
    /// Returns the numeric function index within the owning [`LinkedBytecode`], suitable for
    /// re-entrant [`rils_native::RawVmContext::call_fn_reentrant`] invocations.
    #[inline]
    pub fn raw_id(self) -> u32 {
        self.function as u32
    }
}

/// Reusable virtual machine instance bound to a [`LinkedBytecode`].
///
/// Each `VmInstance` owns isolated module `static`/`const` storage and reuses its
/// frame vector and layout/constructor caches across repeated calls without
/// re-verifying or re-linking the bytecode image.
pub struct VmInstance {
    pub(super) linked: Rc<LinkedBytecodeInner>,
    pub(super) state: vm::VmState,
}

impl BytecodeModule {
    /// Verifies the bytecode once, links all host and type declarations against `host`,
    /// and returns an immutable [`LinkedBytecode`] ready for repeated instantiation.
    pub fn link(&self, host: &BytecodeHost) -> Result<LinkedBytecode, BytecodeError> {
        LinkedBytecode::new(self, host)
    }

    /// Convenience wrapper around [`BytecodeModule::link`] using [`BytecodeHost::standard`].
    pub fn link_standard(&self) -> Result<LinkedBytecode, BytecodeError> {
        self.link(&BytecodeHost::standard())
    }
}

impl LinkedBytecode {
    pub(super) fn new(module: &BytecodeModule, host: &BytecodeHost) -> Result<Self, BytecodeError> {
        module.verify()?;
        let imports = module.resolve_imports(host)?;
        let (linked_types, native_context) = vm::setup::prepare_linked_types(module, host)?;
        let layout_table = Rc::new(LayoutTable::build(
            module,
            linked_types.as_ref(),
            &native_context,
        )?);
        let frame_plans = module
            .functions
            .iter()
            .map(|function| FramePlan::build(function, &layout_table))
            .collect::<Result<Vec<_>, _>>()?
            .into_boxed_slice();
        let compiled_functions = module
            .functions
            .iter()
            .enumerate()
            .map(|(fn_idx, function)| {
                CompiledFunction::compile(module, function, &frame_plans, fn_idx, &layout_table)
            })
            .collect::<Result<Vec<_>, _>>()?
            .into_boxed_slice();
        let native_ref_param_masks = module
            .native_imports
            .iter()
            .map(|import| vm::ops_bridge::native_ref_param_mask(&import.symbol))
            .collect::<Vec<_>>()
            .into_boxed_slice();
        let linked_types = match linked_types {
            std::borrow::Cow::Borrowed(_) => None,
            std::borrow::Cow::Owned(types) => Some(types.into_boxed_slice()),
        };
        let mut exported_functions = HashMap::new();
        for (index, function) in module.functions.iter().enumerate() {
            if function.exported {
                exported_functions
                    .entry(function.name.clone())
                    .or_insert(index);
            }
        }
        let mut default_implementations = HashMap::new();
        for implementation in module.trait_implementations("Default") {
            if let Some(&function) = implementation.methods.get("default") {
                default_implementations
                    .entry(implementation.target.clone())
                    .or_insert(function);
            }
        }
        let record_constructors = (0..layout_table.len())
            .map(|_| OnceCell::new())
            .collect::<Vec<_>>()
            .into_boxed_slice();
        Ok(Self {
            inner: Rc::new(LinkedBytecodeInner {
                id: NEXT_LINKED_ID.fetch_add(1, Ordering::Relaxed),
                module: module.clone(),
                linked_types,
                imports: imports.into_boxed_slice(),
                host_value_formatter: host.host_value_formatter.clone(),
                native_context: Rc::new(native_context),
                layout_table,
                record_constructors,
                variant_constructors: RefCell::new(HashMap::new()),
                frame_plans,
                compiled_functions,
                native_ref_param_masks,
                exported_functions,
                default_implementations,
            }),
        })
    }

    /// Returns the underlying verified [`BytecodeModule`].
    pub fn module(&self) -> &BytecodeModule {
        &self.inner.module
    }

    /// Returns the link-time resolved [`LayoutTable`] for this linked image.
    #[doc(hidden)]
    pub fn layout_table(&self) -> &LayoutTable {
        &self.inner.layout_table
    }

    /// Returns the link-time [`FramePlan`] for every function in this linked image.
    #[doc(hidden)]
    pub fn frame_plans(&self) -> &[FramePlan] {
        &self.inner.frame_plans
    }

    /// Returns the link-time [`FramePlan`] for a resolved [`FunctionHandle`].
    #[doc(hidden)]
    pub fn frame_plan(&self, handle: FunctionHandle) -> Option<&FramePlan> {
        (handle.linked_id == self.inner.id)
            .then(|| self.inner.frame_plans.get(handle.function))
            .flatten()
    }

    /// Resolves an exported function name once into an O(1) [`FunctionHandle`].
    pub fn function_handle(&self, name: &str) -> Result<FunctionHandle, BytecodeError> {
        self.inner.function_handle(name)
    }

    /// Creates a reusable [`VmInstance`] with isolated module static storage and default limits.
    pub fn instantiate(&self) -> Result<VmInstance, BytecodeError> {
        self.instantiate_with_limits(ExecutionLimits::default())
    }

    /// Creates a reusable [`VmInstance`] with isolated module static storage and custom `limits`.
    pub fn instantiate_with_limits(
        &self,
        limits: ExecutionLimits,
    ) -> Result<VmInstance, BytecodeError> {
        let slots = vm::setup::materialize_module_slots(&self.inner)?;
        Ok(VmInstance {
            linked: Rc::clone(&self.inner),
            state: vm::VmState::new(slots, limits),
        })
    }
}

impl VmInstance {
    /// Returns a handle to the [`LinkedBytecode`] backing this instance.
    pub fn linked(&self) -> LinkedBytecode {
        LinkedBytecode {
            inner: Rc::clone(&self.linked),
        }
    }

    /// Returns the execution limits applied to each top-level invocation on this instance.
    pub fn limits(&self) -> ExecutionLimits {
        ExecutionLimits::new(self.state.max_steps, self.state.max_call_depth)
    }

    /// Updates the execution limits applied to subsequent top-level invocations.
    pub fn set_limits(&mut self, limits: ExecutionLimits) {
        self.state.max_steps = limits.max_steps;
        self.state.max_call_depth = limits.max_call_depth;
    }

    /// Resolves an exported function name once into an O(1) [`FunctionHandle`].
    pub fn function_handle(&self, name: &str) -> Result<FunctionHandle, BytecodeError> {
        self.linked.function_handle(name)
    }

    /// Executes the module entry point (`fn main()` or top-level script body).
    pub fn execute(&mut self) -> Result<rils_execution::RilsValue, BytecodeError> {
        self.execute_value().map(rils_execution::RilsValue::new)
    }

    /// Formats `value` using `core::fmt::Debug`, invoking any script `Debug`
    /// implementation in this module and falling back to native structural
    /// debug formatting.
    pub fn format_debug(
        &mut self,
        value: &rils_execution::RilsValue,
    ) -> Result<String, BytecodeError> {
        let mut vm = VirtualMachine::from_linked(&self.linked, &mut self.state);
        vm.state.steps = 0;
        vm.state.root_is_module_entry = false;
        vm.unwind_to(0);
        let spec = rils_frontend::format::FormatSpec {
            kind: rils_frontend::format::FormatKind::Debug,
            ..Default::default()
        };
        vm.format_value(value.as_inner_value(), &spec, Span::default())
    }

    #[doc(hidden)]
    pub fn execute_value(&mut self) -> Result<Value, BytecodeError> {
        VirtualMachine::from_linked(&self.linked, &mut self.state).run_entry()
    }

    /// Calls an exported function by name without re-verifying or re-linking.
    pub fn call(
        &mut self,
        name: &str,
        arguments: Vec<Value>,
    ) -> Result<rils_execution::RilsValue, BytecodeError> {
        self.call_value(name, arguments)
            .map(rils_execution::RilsValue::new)
    }

    #[doc(hidden)]
    pub fn call_value(
        &mut self,
        name: &str,
        arguments: Vec<Value>,
    ) -> Result<Value, BytecodeError> {
        let handle = self.function_handle(name)?;
        self.call_handle_value(handle, arguments)
    }

    /// Calls an exported function using a pre-resolved [`FunctionHandle`].
    pub fn call_handle(
        &mut self,
        handle: FunctionHandle,
        arguments: Vec<Value>,
    ) -> Result<rils_execution::RilsValue, BytecodeError> {
        self.call_handle_value(handle, arguments)
            .map(rils_execution::RilsValue::new)
    }

    #[doc(hidden)]
    pub fn call_handle_value(
        &mut self,
        handle: FunctionHandle,
        arguments: Vec<Value>,
    ) -> Result<Value, BytecodeError> {
        if handle.linked_id != self.linked.id {
            return Err(BytecodeError::new(
                "function handle belongs to a different linked bytecode module",
                Span::default(),
            ));
        }
        VirtualMachine::from_linked(&self.linked, &mut self.state)
            .run_function(handle.function, arguments)
    }

    /// Constructs the `Default` value for `target` on this instance.
    pub fn construct_default(
        &mut self,
        target: &str,
    ) -> Result<rils_execution::RilsValue, BytecodeError> {
        self.construct_default_value(target)
            .map(rils_execution::RilsValue::new)
    }

    #[doc(hidden)]
    pub fn construct_default_value(&mut self, target: &str) -> Result<Value, BytecodeError> {
        let function = self
            .linked
            .default_implementations
            .get(target)
            .copied()
            .ok_or_else(|| {
                if self
                    .linked
                    .module
                    .trait_implementations("Default")
                    .any(|implementation| implementation.target == target)
                {
                    BytecodeError::new(
                        format!("`Default` implementation for `{target}` has no `default` method"),
                        Span::default(),
                    )
                } else {
                    BytecodeError::new(
                        format!("type `{target}` does not implement `Default`"),
                        Span::default(),
                    )
                }
            })?;
        VirtualMachine::from_linked(&self.linked, &mut self.state)
            .run_function(function, Vec::new())
    }

    /// Invokes a trait method on `receiver` using this instance without re-linking.
    pub fn call_trait_method(
        &mut self,
        target: &str,
        trait_name: &str,
        method_name: &str,
        receiver: &mut Value,
        arguments: Vec<Value>,
    ) -> Result<rils_execution::RilsValue, BytecodeError> {
        self.call_trait_method_value(target, trait_name, method_name, receiver, arguments)
            .map(rils_execution::RilsValue::new)
    }

    #[doc(hidden)]
    pub fn call_trait_method_value(
        &mut self,
        target: &str,
        trait_name: &str,
        method_name: &str,
        receiver: &mut Value,
        mut arguments: Vec<Value>,
    ) -> Result<Value, BytecodeError> {
        let implementation = self
            .linked
            .module
            .trait_implementations
            .iter()
            .find(|implementation| {
                trait_name_matches(&implementation.trait_name, trait_name)
                    && implementation.target == target
            })
            .ok_or_else(|| {
                BytecodeError::new(
                    format!("type `{target}` does not implement `{trait_name}`"),
                    Span::default(),
                )
            })?;
        let function = implementation
            .methods
            .get(method_name)
            .copied()
            .ok_or_else(|| {
                BytecodeError::new(
                    format!("trait `{trait_name}` has no method `{method_name}` for `{target}`"),
                    Span::default(),
                )
            })?;
        let storage = Rc::new(RefCell::new(StorageSlot::uninitialized(true)));
        storage.borrow_mut().initialize(receiver.clone());
        arguments.insert(
            0,
            Value::from_reference(Rc::new(super::ReferenceValue::new_storage(
                storage.clone(),
                true,
            ))),
        );
        let result = VirtualMachine::from_linked(&self.linked, &mut self.state)
            .run_function(function, arguments);
        *receiver = storage.borrow().read().map_err(|_| {
            BytecodeError::new(
                format!("trait method `{trait_name}::{method_name}` moved its receiver"),
                Span::default(),
            )
        })?;
        result
    }
}
