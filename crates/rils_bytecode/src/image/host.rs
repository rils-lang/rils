use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap, HashSet},
    rc::Rc,
};

use rils_native::{RawNativeError, RawSlot, RawVmContext};

use crate::{types::FunctionSignature, value::Value};

use super::{
    call_core_import, core_imports, resolve_core_import,
    typed_host::{
        IntoRilsSlot, RawHostFn, RilsHostArgs, TypedFallibleHostHandler, TypedHostHandler,
    },
};

pub const BYTECODE_HOST_ABI_VERSION: u32 = rils_host::HOST_CONTRACT_ABI_VERSION;

pub type BytecodeHostHandler = rils_execution::value::HostFunctionHandler;

#[derive(Clone)]
pub(super) enum HostBindingKind {
    TypedRaw(Rc<RawHostFn>),
    DynamicValue(Rc<BytecodeHostHandler>),
}

#[derive(Clone)]
pub(super) struct HostBinding {
    pub signature: FunctionSignature,
    pub capability: String,
    pub kind: HostBindingKind,
    pub context: Option<(&'static str, crate::runtime_builtins::NativeServices)>,
}

#[derive(Clone)]
pub struct BytecodeHost {
    pub(super) abi_version: u32,
    pub(super) capabilities: HashSet<String>,
    pub(super) functions: HashMap<String, Vec<HostBinding>>,
    pub(super) host_value_formatter: Option<Rc<crate::HostValueFormatter>>,
    pub(super) declarations: crate::runtime_builtins::NativeOwnedContext,
    type_contract: Option<crate::HostContract>,
    env: Rc<RefCell<rils_execution::EnvConfig>>,
}

impl BytecodeHost {
    pub fn new(abi_version: u32) -> Self {
        Self {
            abi_version,
            capabilities: HashSet::new(),
            functions: HashMap::new(),
            host_value_formatter: None,
            declarations: Default::default(),
            type_contract: None,
            env: Rc::new(RefCell::new(rils_execution::EnvConfig::default())),
        }
    }

    pub fn standard() -> Self {
        let mut host = Self::new(BYTECODE_HOST_ABI_VERSION);
        host.allow_capability("core");
        for (name, signature) in core_imports() {
            let import_name = name.to_string();
            let operation = resolve_core_import(name)
                .unwrap_or_else(|| panic!("standard core import `{name}` has no operation ID"));
            host.register_function(import_name, signature, "core", move |arguments| {
                call_core_import(operation, arguments)
            })
            .expect("standard core imports are unique");
            if let Some(declaration) = rils_builtins::builtin_function(name)
                && declaration.entry.is_some()
            {
                host.functions.get_mut(name).expect("registered core entry")[0].context = Some((
                    declaration.native_symbol.unwrap_or(declaration.path),
                    Default::default(),
                ));
            }
        }
        host
    }

    /// Register the authoritative manifest types before executing bytecode.
    /// Custom Rust host declarations keep their own Copy policy.
    pub fn register_host_contract(&mut self, contract: &crate::HostContract) -> Result<(), String> {
        let mut type_contract = self.type_contract.clone().unwrap_or_else(|| {
            crate::HostContract::with_versions(
                contract.host_abi_version(),
                contract.contract_version(),
            )
            .expect("valid host contract versions")
        });
        type_contract.merge(contract)?;
        let context =
            crate::runtime_builtins::NativeOwnedContext::from_host_contract(&type_contract)?;
        let mut declarations = self.declarations.clone();
        for definition in context.hosts {
            if declarations
                .enums
                .iter()
                .any(|existing| existing.name == definition.name)
            {
                return Err(format!(
                    "conflicting host declaration `{}`",
                    definition.name
                ));
            }
            if let Some(existing) = declarations
                .hosts
                .iter()
                .find(|existing| existing.name == definition.name)
            {
                if existing.base_types != definition.base_types {
                    return Err(format!(
                        "conflicting host declaration `{}`",
                        definition.name
                    ));
                }
            } else {
                declarations.hosts.push(definition);
            }
        }
        for definition in context.enums {
            if declarations
                .hosts
                .iter()
                .any(|existing| existing.name == definition.name)
            {
                return Err(format!(
                    "conflicting host declaration `{}`",
                    definition.name
                ));
            }
            if let Some(existing) = declarations
                .enums
                .iter()
                .find(|existing| existing.name == definition.name)
            {
                if self
                    .type_contract
                    .as_ref()
                    .and_then(|contract| contract.host_type(&existing.name))
                    != type_contract.host_type(&definition.name)
                {
                    return Err(format!(
                        "conflicting host enum declaration `{}`",
                        definition.name
                    ));
                }
            } else {
                declarations.enums.push(definition);
            }
        }
        self.declarations = declarations;
        self.type_contract = Some(type_contract);
        Ok(())
    }

    pub fn register_host_type(
        &mut self,
        definition: Rc<rils_execution::value::HostType>,
    ) -> Result<(), String> {
        if self
            .declarations
            .enums
            .iter()
            .any(|existing| existing.name == definition.name)
        {
            return Err(format!(
                "conflicting host declaration `{}`",
                definition.name
            ));
        }
        if let Some(existing) = self
            .declarations
            .hosts
            .iter()
            .find(|existing| existing.name == definition.name)
        {
            if Rc::ptr_eq(existing, &definition) {
                return Ok(());
            }
            return Err(format!(
                "host type `{}` is already registered",
                definition.name
            ));
        }
        self.declarations.hosts.push(definition);
        Ok(())
    }

    pub fn allow_capability(&mut self, capability: impl Into<String>) {
        self.capabilities.insert(capability.into());
    }

    pub fn enable_standard_io(&mut self) -> Result<(), String> {
        self.set_shared_output_handler(crate::output::default_output_handler())?;
        self.set_shared_error_output_handler(crate::output::default_error_output_handler())
    }

    pub fn set_output_handler<F>(&mut self, handler: F) -> Result<(), String>
    where
        F: Fn(&str, bool) -> Result<(), String> + 'static,
    {
        self.set_shared_output_handler(Rc::new(handler))
    }

    pub fn reset_output_handler(&mut self) -> Result<(), String> {
        self.set_shared_output_handler(crate::output::default_output_handler())
    }

    pub fn set_error_output_handler<F>(&mut self, handler: F) -> Result<(), String>
    where
        F: Fn(&str, bool) -> Result<(), String> + 'static,
    {
        self.set_shared_error_output_handler(Rc::new(handler))
    }

    pub fn reset_error_output_handler(&mut self) -> Result<(), String> {
        self.set_shared_error_output_handler(crate::output::default_error_output_handler())
    }

    pub fn set_host_value_formatter<F>(&mut self, formatter: F)
    where
        F: Fn(&Value, crate::HostFormatSpec) -> Result<Option<String>, String> + 'static,
    {
        self.host_value_formatter = Some(Rc::new(formatter));
    }

    pub fn reset_host_value_formatter(&mut self) {
        self.host_value_formatter = None;
    }

    pub(crate) fn set_shared_output_handler(
        &mut self,
        handler: Rc<crate::OutputHandler>,
    ) -> Result<(), String> {
        self.update_output_services(|services| services.output = Some(handler.clone()))
    }

    pub(crate) fn set_shared_error_output_handler(
        &mut self,
        handler: Rc<crate::OutputHandler>,
    ) -> Result<(), String> {
        self.update_output_services(|services| services.error_output = Some(handler.clone()))
    }

    fn update_output_services(
        &mut self,
        mut update: impl FnMut(&mut crate::runtime_builtins::NativeServices),
    ) -> Result<(), String> {
        for declaration in rils_builtins::BUILTINS
            .iter()
            .filter(|item| item.entry.is_some_and(|entry| entry.output))
        {
            let rils_builtins::BuiltinBackend::Host(capability) = declaration.backend else {
                continue;
            };
            self.enable_standard_capability(capability)?;
            let symbol = declaration.native_symbol.unwrap_or(declaration.path);
            if let Some(bindings) = self.functions.get_mut(declaration.path) {
                for binding in bindings {
                    let (_, services) = binding
                        .context
                        .get_or_insert_with(|| (symbol, Default::default()));
                    update(services);
                }
            }
        }
        Ok(())
    }

    pub fn enable_standard_fs(&mut self) -> Result<(), String> {
        self.enable_standard_capability("std::fs")
    }

    pub fn enable_standard_env(&mut self) -> Result<(), String> {
        self.enable_standard_capability("std::env")
    }

    pub fn enable_standard_process(&mut self) -> Result<(), String> {
        self.enable_standard_capability("std::process")
    }

    pub fn enable_standard_time(&mut self) -> Result<(), String> {
        self.enable_standard_capability("std::time")
    }

    /// Synchronizes `std::*` host capabilities with `permissions`.
    ///
    /// Allowed standard capabilities are enabled (preserving any already-installed custom
    /// output handler); disallowed standard capabilities are revoked.
    pub fn apply_std_permissions(
        &mut self,
        permissions: &rils_project::StdPermissions,
    ) -> Result<(), String> {
        for capability in Self::standard_library_capabilities() {
            if permissions.allows(capability) {
                self.enable_standard_capability(capability)?;
            } else {
                self.capabilities.remove(capability);
            }
        }
        Ok(())
    }

    /// Creates a standard host configured with the supplied `std::*` permission policy.
    pub fn with_std_permissions(
        permissions: &rils_project::StdPermissions,
    ) -> Result<Self, String> {
        let mut host = Self::standard();
        host.apply_std_permissions(permissions)?;
        Ok(host)
    }

    pub fn set_args<I, S>(&mut self, args: I)
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.env.borrow_mut().args = Some(Rc::from(
            args.into_iter().map(Into::into).collect::<Vec<String>>(),
        ));
    }

    pub fn clear_args(&mut self) {
        self.env.borrow_mut().args = None;
    }

    pub fn set_env_vars<I, K, V>(&mut self, vars: I)
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        self.env.borrow_mut().vars = Some(Rc::new(
            vars.into_iter()
                .map(|(key, value)| (key.into(), value.into()))
                .collect::<BTreeMap<String, String>>(),
        ));
    }

    pub fn clear_env_vars(&mut self) {
        self.env.borrow_mut().vars = None;
    }

    pub fn enable_standard_library(&mut self) -> Result<(), String> {
        for capability in Self::standard_library_capabilities() {
            self.enable_standard_capability(capability)?;
        }
        Ok(())
    }

    pub fn standard_library_capabilities() -> Vec<&'static str> {
        rils_builtins::standard_host_capabilities()
    }

    pub fn enable_standard_library_capability(&mut self, capability: &str) -> Result<(), String> {
        if !Self::standard_library_capabilities().contains(&capability) {
            return Err(format!(
                "unknown standard-library capability `{capability}`"
            ));
        }
        self.enable_standard_capability(capability)
    }

    pub fn register_function<F>(
        &mut self,
        name: impl Into<String>,
        signature: FunctionSignature,
        capability: impl Into<String>,
        function: F,
    ) -> Result<(), String>
    where
        F: Fn(&[Value]) -> Result<Value, String> + 'static,
    {
        let name = name.into();
        if self.functions.get(&name).is_some_and(|bindings| {
            bindings
                .iter()
                .any(|binding| binding.signature == signature)
        }) {
            return Err(format!(
                "bytecode host function `{name}` is already registered with that signature"
            ));
        }
        self.functions.entry(name).or_default().push(HostBinding {
            signature,
            capability: capability.into(),
            kind: HostBindingKind::DynamicValue(Rc::new(move |arguments| function(&arguments))),
            context: None,
        });
        Ok(())
    }

    /// Registers a low-level zero-`Value` host function receiving raw linear [`RawSlot`]
    /// arguments and writing directly into the destination [`RawSlot`].
    pub fn register_raw_host_function<F>(
        &mut self,
        name: impl Into<String>,
        signature: FunctionSignature,
        capability: impl Into<String>,
        function: F,
    ) -> Result<(), String>
    where
        F: Fn(&mut dyn RawVmContext, &[RawSlot], RawSlot) -> Result<(), RawNativeError> + 'static,
    {
        let name = name.into();
        if self.functions.get(&name).is_some_and(|bindings| {
            bindings
                .iter()
                .any(|binding| binding.signature == signature)
        }) {
            return Err(format!(
                "bytecode host function `{name}` is already registered with that signature"
            ));
        }
        self.functions.entry(name).or_default().push(HostBinding {
            signature,
            capability: capability.into(),
            kind: HostBindingKind::TypedRaw(Rc::new(function)),
            context: None,
        });
        Ok(())
    }

    /// Registers a strongly-typed infallible Rust closure or function whose [`FunctionSignature`]
    /// is derived from `Args` and `Ret` at compile time, executing directly on linear VM slots
    /// without `Value` boxing.
    pub fn register_typed<Args, Ret, F>(
        &mut self,
        name: impl Into<String>,
        capability: impl Into<String>,
        function: F,
    ) -> Result<(), String>
    where
        Args: RilsHostArgs + 'static,
        Ret: IntoRilsSlot + 'static,
        F: TypedHostHandler<Args, Ret> + 'static,
    {
        let signature = FunctionSignature::fixed(Args::param_types(), Ret::rils_type());
        self.register_raw_host_function(name, signature, capability, move |ctx, args, ret| unsafe {
            function.invoke_raw(ctx, args, ret)
        })
    }

    /// Fallible variant of [`BytecodeHost::register_typed`] for Rust functions returning
    /// `Result<Ret, String>`.
    pub fn register_typed_fallible<Args, Ret, F>(
        &mut self,
        name: impl Into<String>,
        capability: impl Into<String>,
        function: F,
    ) -> Result<(), String>
    where
        Args: RilsHostArgs + 'static,
        Ret: IntoRilsSlot + 'static,
        F: TypedFallibleHostHandler<Args, Ret> + 'static,
    {
        let signature = FunctionSignature::fixed(Args::param_types(), Ret::rils_type());
        self.register_raw_host_function(name, signature, capability, move |ctx, args, ret| unsafe {
            function.invoke_raw_fallible(ctx, args, ret)
        })
    }

    fn enable_standard_capability(&mut self, capability: &str) -> Result<(), String> {
        self.allow_capability(capability);
        for (name, function) in crate::standard_library::bytecode_host_functions() {
            if !name.starts_with(capability) || self.functions.contains_key(&name) {
                continue;
            }
            let signature = function
                .signature
                .clone()
                .ok_or_else(|| format!("standard function `{name}` has no signature"))?;
            let context = rils_builtins::builtin_function(&name)
                .filter(|declaration| declaration.entry.is_some())
                .map(|declaration| {
                    (
                        declaration.native_symbol.unwrap_or(declaration.path),
                        Default::default(),
                    )
                });
            let handler: Rc<BytecodeHostHandler> = if capability == "std::env" {
                let env = self.env.clone();
                let inner = function.function.clone();
                Rc::new(move |arguments| {
                    let snapshot = env.borrow().clone();
                    rils_execution::with_env_config(&snapshot, || inner(arguments))
                })
            } else {
                function.function.clone()
            };
            self.functions.entry(name).or_default().push(HostBinding {
                context,
                signature,
                capability: capability.into(),
                kind: HostBindingKind::DynamicValue(handler),
            });
        }
        Ok(())
    }
}

impl Default for BytecodeHost {
    fn default() -> Self {
        Self::standard()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BytecodeImport {
    pub name: String,
    pub signature: FunctionSignature,
    pub abi_version: u32,
    pub capability: String,
}
