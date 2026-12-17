use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
};

use crate::{
    ast::{BinaryOp, UnaryOp},
    environment::{AssignError, StorageSlot},
    hir::{HirLiteral, HirTypeDefinition},
    mir::{
        MirFieldAccess, MirFunction, MirInstruction, MirNumericUnaryKind, MirProgram, MirTerminator,
    },
    source::{SourceFile, SourceId, Span},
    types::{FloatType, FunctionSignature, IntegerType, Type},
    value::{BytecodeIteratorValue, EnumType, ReferenceValue, StructType, Value},
};

mod borrow;
mod bridge;
mod compiler;
mod containers;
mod copy_targets;
mod core_imports;
mod error;
mod format;
mod host;
mod instance;
mod instruction;
pub mod layout;
mod native_import;
mod operators;
mod prune;
mod raw_native;
mod raw_ops;
mod typed_host;
mod verifier;
mod vm;
mod vm_op;
mod vm_stack;
mod vm_string;

pub(in crate::image) use vm_string::VmString;

pub(crate) use compiler::compile_program_with_host_and_session_incremental;
#[cfg(test)]
pub(crate) use compiler::compile_program_with_host_and_sources;
pub use compiler::{compile, compile_with_host};
use core_imports::*;
pub use error::BytecodeError;
pub use format::{BYTECODE_FORMAT_VERSION, BYTECODE_LANGUAGE_VERSION, BytecodeFormatError};
pub use host::{BYTECODE_HOST_ABI_VERSION, BytecodeHost, BytecodeHostHandler, BytecodeImport};
pub use instance::{FunctionHandle, LinkedBytecode, VmInstance};
use instruction::Instruction;
pub use layout::{
    DropLocalEntry, FieldLayout, FramePlan, LayoutFlags, LayoutId, LayoutTable, LocalStorageKind,
    SlotPlan, VariantCaseLayout, VmLayout, VmLayoutKind,
};
use operators::*;
pub use prune::{PruneMode, PruneOptions, PruneStats};
pub use rils_native::{
    RawCursorVTable, RawLayoutView, RawNativeError, RawNativeFn, RawSlot, RawVmContext,
};
pub use typed_host::{
    FromRilsRef, FromRilsSlot, IntoRilsSlot, MAX_TYPED_ARGS, RawHostFn, RefArg, RefStr, RilsArgs,
    RilsHostArgs, RilsType, TypedFallibleHostHandler, TypedFn, TypedHostHandler,
};
use vm::VirtualMachine;

pub use rils_compiler::CompileError;
pub use rils_host::{
    HOST_CONTRACT_ABI_VERSION, HOST_CONTRACT_HASH_ALGORITHM, HOST_MANIFEST_FORMAT_VERSION,
    HOST_MANIFEST_HEADER_SIZE, HOST_MANIFEST_JSON_FORMAT_VERSION, HOST_MANIFEST_JSON_MAX_BYTES,
    HOST_MANIFEST_MAGIC, HOST_MANIFEST_MAX_BYTES, HOST_MANIFEST_MAX_FUNCTIONS,
    HOST_MANIFEST_MAX_MODULES, HOST_MANIFEST_MAX_PARAMETERS, HOST_MANIFEST_MAX_TYPES, HostCallKind,
    HostContract, HostEnumDefinition, HostFunctionDeclaration, HostModuleDeclaration, HostReceiver,
    HostThreadAffinity, HostTypeDeclaration, HostTypeTransport, HostValueLayout,
};

#[derive(Clone)]
pub struct BytecodeModule {
    data: Vec<rils_frontend::constant_data::DataSlot>,
    instance_data: Option<Rc<std::cell::OnceCell<borrow::ModuleSlots>>>,
    sources: Vec<SourceFile>,
    functions: Vec<BytecodeFunction>,
    types: Vec<RuntimeType>,
    imports: Vec<BytecodeImport>,
    native_imports: Vec<BytecodeNativeImport>,
    native_targets: Rc<[crate::runtime_builtins::LinkedNative<BytecodeError>]>,
    iterators: HashMap<String, BytecodeIteratorMethods>,
    trait_implementations: Vec<BytecodeTraitImplementation>,
    entry: usize,
    pub(crate) executable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct BytecodeNativeImport {
    symbol: String,
    signature: FunctionSignature,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BytecodeTraitImplementation {
    target: String,
    trait_name: String,
    source: SourceId,
    methods: HashMap<String, usize>,
    generic_methods: Vec<(String, usize)>,
}

impl BytecodeTraitImplementation {
    pub fn target(&self) -> &str {
        &self.target
    }

    pub fn trait_name(&self) -> &str {
        &self.trait_name
    }

    pub fn source(&self) -> SourceId {
        self.source
    }

    pub fn methods(&self) -> impl Iterator<Item = &str> {
        self.methods.keys().map(String::as_str)
    }
}

#[derive(Clone, Default)]
struct BytecodeIteratorMethods {
    into_iter: Option<usize>,
    next: Option<usize>,
}

#[derive(Clone)]
enum RuntimeType {
    Struct(Rc<StructType>),
    Enum(Rc<EnumType>),
}

#[derive(Clone)]
struct BytecodeFunction {
    capability: rils_frontend::semantic::CallableKind,
    parameter_capabilities: Vec<Option<rils_frontend::semantic::CallableKind>>,
    name: String,
    exported: bool,
    constants: Vec<Constant>,
    instructions: Vec<SpannedInstruction>,
    register_count: usize,
    register_types: Vec<Type>,
    local_count: usize,
    local_mutability: Vec<bool>,
    local_types: Vec<Type>,
    parameter_count: usize,
    parameter_types: Vec<Type>,
    return_type: Type,
    capture_count: usize,
    captured_locals: Vec<usize>,
    span: Span,
}

impl BytecodeModule {
    fn verify_and_link(mut self) -> Result<Self, BytecodeError> {
        self.verify()?;
        self.link_native_imports()?;
        Ok(self)
    }

    /// Creates independent static storage shared by calls through this instance.
    pub fn instantiate(&self) -> Self {
        let mut instance = self.clone();
        instance.instance_data = Some(Rc::default());
        instance
    }

    fn initial_slots(
        &self,
        linked: &Rc<instance::LinkedBytecodeInner>,
    ) -> Result<Option<borrow::ModuleSlots>, BytecodeError> {
        if self.data.is_empty() {
            return Ok(None);
        }
        if let Some(existing) = self.instance_data.as_ref().and_then(|cell| cell.get()) {
            return Ok(Some(Rc::clone(existing)));
        }
        let Some(slots) = vm::setup::materialize_module_slots(linked)? else {
            return Ok(None);
        };
        if let Some(cell) = &self.instance_data {
            let _ = cell.set(Rc::clone(&slots));
        }
        Ok(Some(slots))
    }

    pub fn sources(&self) -> &[SourceFile] {
        &self.sources
    }

    pub fn source_name(&self, source: SourceId) -> Option<&str> {
        self.sources
            .iter()
            .find(|file| file.id == source)
            .map(|file| file.name.as_str())
    }

    pub fn trait_implementations(
        &self,
        trait_name: &str,
    ) -> impl Iterator<Item = &BytecodeTraitImplementation> {
        self.trait_implementations
            .iter()
            .filter(move |implementation| {
                trait_name_matches(&implementation.trait_name, trait_name)
            })
    }

    pub fn construct_default_with_host_and_limit(
        &self,
        target: &str,
        host: &BytecodeHost,
        max_steps: usize,
    ) -> Result<rils_execution::RilsValue, BytecodeError> {
        self.construct_default_value_with_host_and_limit(target, host, max_steps)
            .map(rils_execution::RilsValue::new)
    }

    #[doc(hidden)]
    pub fn construct_default_value_with_host_and_limit(
        &self,
        target: &str,
        host: &BytecodeHost,
        max_steps: usize,
    ) -> Result<Value, BytecodeError> {
        let implementation = self
            .trait_implementations("Default")
            .find(|implementation| implementation.target == target)
            .ok_or_else(|| {
                BytecodeError::new(
                    format!("type `{target}` does not implement `Default`"),
                    Span::default(),
                )
            })?;
        let function = implementation
            .methods
            .get("default")
            .copied()
            .ok_or_else(|| {
                BytecodeError::new(
                    format!("`Default` implementation for `{target}` has no `default` method"),
                    Span::default(),
                )
            })?;
        self.call_function_with_host_and_limit(function, Vec::new(), host, max_steps)
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "the public trait dispatch API keeps target, method, host, and budget explicit"
    )]
    pub fn call_trait_method_with_host_and_limit(
        &self,
        target: &str,
        trait_name: &str,
        method_name: &str,
        receiver: &mut Value,
        arguments: Vec<Value>,
        host: &BytecodeHost,
        max_steps: usize,
    ) -> Result<rils_execution::RilsValue, BytecodeError> {
        self.call_trait_method_value_with_host_and_limit(
            target,
            trait_name,
            method_name,
            receiver,
            arguments,
            host,
            max_steps,
        )
        .map(rils_execution::RilsValue::new)
    }

    #[doc(hidden)]
    #[allow(
        clippy::too_many_arguments,
        reason = "the host trait dispatch bridge keeps the existing raw receiver"
    )]
    pub fn call_trait_method_value_with_host_and_limit(
        &self,
        target: &str,
        trait_name: &str,
        method_name: &str,
        receiver: &mut Value,
        mut arguments: Vec<Value>,
        host: &BytecodeHost,
        max_steps: usize,
    ) -> Result<Value, BytecodeError> {
        let implementation = self
            .trait_implementations(trait_name)
            .find(|implementation| implementation.target == target)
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
            Value::from_reference(Rc::new(ReferenceValue::new_storage(storage.clone(), true))),
        );
        let result = self.call_function_with_host_and_limit(function, arguments, host, max_steps);
        *receiver = storage.borrow().read().map_err(|_| {
            BytecodeError::new(
                format!("trait method `{trait_name}::{method_name}` moved its receiver"),
                Span::default(),
            )
        })?;
        result
    }

    fn call_function_with_host_and_limit(
        &self,
        function: usize,
        arguments: Vec<Value>,
        host: &BytecodeHost,
        max_steps: usize,
    ) -> Result<Value, BytecodeError> {
        let bytecode_function = self.functions.get(function).ok_or_else(|| {
            BytecodeError::new(
                "trait method function index is out of bounds",
                Span::default(),
            )
        })?;
        if bytecode_function.capture_count != 0 {
            return Err(BytecodeError::new(
                format!(
                    "function `{}` requires a closure environment",
                    bytecode_function.name
                ),
                bytecode_function.span,
            ));
        }
        let linked = self.link(host)?;
        let slots = self.initial_slots(&linked.inner)?;
        let mut state = vm::VmState::new(
            slots,
            crate::ExecutionLimits {
                max_steps,
                ..crate::ExecutionLimits::default()
            },
        );
        VirtualMachine::from_linked(&linked.inner, &mut state).run_function(function, arguments)
    }

    pub fn execute(&self) -> Result<rils_execution::RilsValue, BytecodeError> {
        self.execute_value().map(rils_execution::RilsValue::new)
    }

    #[doc(hidden)]
    pub fn execute_value(&self) -> Result<Value, BytecodeError> {
        self.execute_value_with_host_and_limits(
            &BytecodeHost::standard(),
            crate::ExecutionLimits::default(),
        )
    }

    #[doc(hidden)]
    pub fn execute_value_with_host(&self, host: &BytecodeHost) -> Result<Value, BytecodeError> {
        self.execute_value_with_host_and_limits(host, crate::ExecutionLimits::default())
    }

    #[doc(hidden)]
    pub fn execute_value_with_limit(&self, max_steps: usize) -> Result<Value, BytecodeError> {
        self.execute_value_with_host_and_limits(
            &BytecodeHost::standard(),
            crate::ExecutionLimits {
                max_steps,
                ..crate::ExecutionLimits::default()
            },
        )
    }

    #[doc(hidden)]
    pub fn execute_value_with_limits(
        &self,
        limits: crate::ExecutionLimits,
    ) -> Result<Value, BytecodeError> {
        self.execute_value_with_host_and_limits(&BytecodeHost::standard(), limits)
    }

    pub fn execute_with_limit(
        &self,
        max_steps: usize,
    ) -> Result<rils_execution::RilsValue, BytecodeError> {
        self.execute_with_limits(crate::ExecutionLimits {
            max_steps,
            ..crate::ExecutionLimits::default()
        })
    }

    pub fn execute_with_limits(
        &self,
        limits: crate::ExecutionLimits,
    ) -> Result<rils_execution::RilsValue, BytecodeError> {
        self.execute_with_host_and_limits(&BytecodeHost::standard(), limits)
    }

    pub fn execute_with_host(
        &self,
        host: &BytecodeHost,
    ) -> Result<rils_execution::RilsValue, BytecodeError> {
        self.execute_with_host_and_limits(host, crate::ExecutionLimits::default())
    }

    pub fn execute_with_host_and_limit(
        &self,
        host: &BytecodeHost,
        max_steps: usize,
    ) -> Result<rils_execution::RilsValue, BytecodeError> {
        self.execute_with_host_and_limits(
            host,
            crate::ExecutionLimits {
                max_steps,
                ..crate::ExecutionLimits::default()
            },
        )
    }

    pub fn execute_with_host_and_limits(
        &self,
        host: &BytecodeHost,
        limits: crate::ExecutionLimits,
    ) -> Result<rils_execution::RilsValue, BytecodeError> {
        self.execute_value_with_host_and_limits(host, limits)
            .map(rils_execution::RilsValue::new)
    }

    #[doc(hidden)]
    pub fn execute_value_with_host_and_limits(
        &self,
        host: &BytecodeHost,
        limits: crate::ExecutionLimits,
    ) -> Result<Value, BytecodeError> {
        self.verify()?;
        if !self.executable {
            return Err(BytecodeError::new(
                "a library without an execution entry cannot run; select a script or a library with `fn main()`",
                Span::default(),
            ));
        }
        let linked = self.link(host)?;
        let slots = self.initial_slots(&linked.inner)?;
        let mut state = vm::VmState::new(slots, limits);
        VirtualMachine::from_linked(&linked.inner, &mut state).run_entry()
    }

    /// Calls a named bytecode function without executing the module entry point.
    ///
    /// This is intended for embedding hosts that keep a compiled module and invoke
    /// stateless script entry points repeatedly. Functions requiring a lexical closure
    /// environment cannot be invoked by name. A read or write of a module binding reports
    /// an initialization error at the access because this entry skips initializers.
    pub fn call(
        &self,
        name: &str,
        arguments: Vec<Value>,
    ) -> Result<rils_execution::RilsValue, BytecodeError> {
        self.call_with_host_and_limits(
            name,
            arguments,
            &BytecodeHost::standard(),
            crate::ExecutionLimits::default(),
        )
    }

    #[doc(hidden)]
    pub fn call_value(&self, name: &str, arguments: Vec<Value>) -> Result<Value, BytecodeError> {
        self.call_value_with_host_and_limits(
            name,
            arguments,
            &BytecodeHost::standard(),
            crate::ExecutionLimits::default(),
        )
    }

    #[doc(hidden)]
    pub fn call_value_with_host_and_limit(
        &self,
        name: &str,
        arguments: Vec<Value>,
        host: &BytecodeHost,
        max_steps: usize,
    ) -> Result<Value, BytecodeError> {
        self.call_value_with_host_and_limits(
            name,
            arguments,
            host,
            crate::ExecutionLimits {
                max_steps,
                ..crate::ExecutionLimits::default()
            },
        )
    }

    pub fn call_with_host_and_limit(
        &self,
        name: &str,
        arguments: Vec<Value>,
        host: &BytecodeHost,
        max_steps: usize,
    ) -> Result<rils_execution::RilsValue, BytecodeError> {
        self.call_with_host_and_limits(
            name,
            arguments,
            host,
            crate::ExecutionLimits {
                max_steps,
                ..crate::ExecutionLimits::default()
            },
        )
    }

    pub fn call_with_host_and_limits(
        &self,
        name: &str,
        arguments: Vec<Value>,
        host: &BytecodeHost,
        limits: crate::ExecutionLimits,
    ) -> Result<rils_execution::RilsValue, BytecodeError> {
        self.call_value_with_host_and_limits(name, arguments, host, limits)
            .map(rils_execution::RilsValue::new)
    }

    #[doc(hidden)]
    pub fn call_value_with_host_and_limits(
        &self,
        name: &str,
        arguments: Vec<Value>,
        host: &BytecodeHost,
        limits: crate::ExecutionLimits,
    ) -> Result<Value, BytecodeError> {
        let linked = self.link(host)?;
        let function = self
            .functions
            .iter()
            .position(|function| function.exported && function.name == name)
            .ok_or_else(|| {
                BytecodeError::new(
                    format!("unknown exported function `{name}`"),
                    Span::default(),
                )
            })?;
        if function == self.entry {
            return Err(BytecodeError::new(
                "the module entry point cannot be called by name",
                Span::default(),
            ));
        }
        let slots = self.initial_slots(&linked.inner)?;
        let mut state = vm::VmState::new(slots, limits);
        VirtualMachine::from_linked(&linked.inner, &mut state).run_function(function, arguments)
    }

    pub fn is_executable(&self) -> bool {
        self.executable
    }

    pub fn imports(&self) -> &[BytecodeImport] {
        &self.imports
    }

    /// Verifies the bytecode and resolves every import against `host` without
    /// executing module code.
    pub fn validate_host(&self, host: &BytecodeHost) -> Result<(), BytecodeError> {
        self.verify()?;
        self.resolve_imports(host).map(|_| ())
    }

    pub fn instruction_count(&self) -> usize {
        self.functions
            .iter()
            .map(|function| function.instructions.len())
            .sum()
    }

    pub fn register_count(&self) -> usize {
        self.functions
            .iter()
            .map(|function| function.register_count)
            .sum()
    }

    pub fn local_count(&self) -> usize {
        self.functions
            .iter()
            .map(|function| function.local_count)
            .sum()
    }

    pub fn function_count(&self) -> usize {
        self.functions.len().saturating_sub(1)
    }

    fn resolve_imports(
        &self,
        host: &BytecodeHost,
    ) -> Result<Vec<host::HostBinding>, BytecodeError> {
        for native_import in &self.native_imports {
            if let Some(capability) = rils_builtins::native_symbol_capability(&native_import.symbol)
                && capability.starts_with("std::")
                && !host.capabilities.contains(capability)
            {
                return Err(BytecodeError::new(
                    format!(
                        "capability `{capability}` required by `{}` is not authorized",
                        native_import.symbol
                    ),
                    Span::default(),
                ));
            }
        }
        self.imports
            .iter()
            .map(|import| {
                if import.abi_version != host.abi_version {
                    return Err(BytecodeError::new(
                        format!(
                            "import `{}` requires host ABI {}, found {}",
                            import.name, import.abi_version, host.abi_version
                        ),
                        Span::default(),
                    ));
                }
                if !host.capabilities.contains(&import.capability) {
                    return Err(BytecodeError::new(
                        format!(
                            "capability `{}` required by import `{}` is not authorized",
                            import.capability, import.name
                        ),
                        Span::default(),
                    ));
                }
                let bindings = host.functions.get(&import.name).ok_or_else(|| {
                    BytecodeError::new(
                        format!("missing bytecode import `{}`", import.name),
                        Span::default(),
                    )
                })?;
                let binding = bindings
                    .iter()
                    .find(|binding| binding.signature == import.signature)
                    .ok_or_else(|| {
                        BytecodeError::new(
                            format!("signature mismatch for import `{}`", import.name),
                            Span::default(),
                        )
                    })?;
                if binding.capability != import.capability {
                    return Err(BytecodeError::new(
                        format!("capability mismatch for import `{}`", import.name),
                        Span::default(),
                    ));
                }
                Ok(binding.clone())
            })
            .collect()
    }
}

fn trait_name_matches(stored: &str, requested: &str) -> bool {
    stored == requested
        || stored
            .rsplit("::")
            .next()
            .is_some_and(|name| name == requested)
}

fn assign_error(error: AssignError, span: Span) -> BytecodeError {
    BytecodeError::new(
        match error {
            AssignError::Undefined => "assignment target is undefined".into(),
            AssignError::Immutable => "cannot assign to immutable local".into(),
            AssignError::TypeMismatch(expected) => {
                format!("assignment value must have type {expected}")
            }
            AssignError::OptionRequiresAnnotation => {
                "Option assignment requires a type annotation".into()
            }
            AssignError::ReferenceEscape => "reference cannot escape its scope".into(),
            AssignError::BorrowedTarget => {
                "cannot replace a value while part of it is referenced".into()
            }
        },
        span,
    )
}

#[derive(Clone)]
enum Constant {
    Unit,
    Bool(bool),
    I8(i8),
    I16(i16),
    I32(i32),
    I64(i64),
    I128(i128),
    Isize(isize),
    U8(u8),
    U16(u16),
    U32(u32),
    U64(u64),
    U128(u128),
    Usize(usize),
    F32(f32),
    F64(f64),
    Char(char),
    String(String),
}

#[derive(Clone)]
struct SpannedInstruction {
    instruction: Instruction,
    span: Span,
}

#[derive(Clone)]
struct BytecodePlace {
    local: usize,
    projections: Vec<BytecodeProjection>,
}

#[derive(Clone)]
enum BytecodeProjection {
    Field(String),
    RecordField { type_id: usize, index: usize },
    TupleField(usize),
    Index(usize),
    Deref,
}

#[cfg(test)]
mod tests;
