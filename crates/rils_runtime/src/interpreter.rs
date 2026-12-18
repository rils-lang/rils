use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
};

mod builtin_methods;
mod builtins;
mod call;
mod construction;
mod deref;
mod evaluation;
mod execution;
mod fields;
mod formatting;
mod host_declarations;
mod native_callback;
mod operators;
mod pattern;
mod place;
mod project;
mod stack;
mod traits;
mod type_check;

use builtins::*;
use fields::FieldAccess;
use pattern::*;
use traits::*;
use type_check::*;

use crate::{
    ast::{
        AssociatedType, BinaryOp, Block, EnumVariant, Expr, GenericParameter, Literal, LogicalOp,
        NamedField, Parameter, Program, Stmt, TraitMethod, UnaryOp,
    },
    environment::{AccessError, AssignError, Environment, EnvironmentRef},
    source::Span,
    types::{FunctionSignature, Type, merge_types},
    value::{
        BoundMethod, BuiltinBoundMethod, BuiltinMethod, EnumType, HostBoundMethod, HostFunction,
        HostType, ModuleValue, NativeFunction, NativeFunctionBody, ReferenceValue, StructType,
        TraitMethodSelector, TraitType, TypeAliasType, UserFunction, Value, VariantConstructor,
        enum_variant_name,
    },
};

#[derive(Clone, Debug, PartialEq)]
pub struct RuntimeError {
    pub message: String,
    pub span: Span,
    pub stack: Vec<String>,
}

impl RuntimeError {
    pub(crate) fn new(message: impl Into<String>, span: Span) -> Self {
        Self {
            message: message.into(),
            span,
            stack: Vec::new(),
        }
    }
}

#[derive(Clone)]
enum Flow {
    Value(Value),
    Return(Value),
    Break(Value),
    Continue,
}

const TRY_RETURN_SIGNAL: &str = "#rils_try_return";
const CONTROL_FLOW_SIGNAL: &str = "#rils_control_flow";

pub struct Interpreter {
    globals: EnvironmentRef,
    pub(crate) installed_host_types: rils_host::HostContract,
    steps: usize,
    limits: crate::ExecutionLimits,
    function_depth: usize,
    pending_return: Option<Value>,
    pending_loop_flow: Option<Flow>,
    pending_exit_code: Option<i32>,
    output_handler: Rc<crate::OutputHandler>,
    error_output_handler: Rc<crate::OutputHandler>,
    host_value_formatter: Option<Rc<crate::HostValueFormatter>>,
    env: rils_execution::EnvConfig,
    std_permissions: rils_project::StdPermissions,
    semantic_expression_ids: Option<Rc<rils_frontend::semantic::ExpressionIdentityMap>>,
    semantic_pattern_ids: Option<Rc<rils_frontend::semantic::PatternIdentityMap>>,
    typeck_results: Option<Rc<rils_frontend::TypeckResults>>,
    field_lookups: RefCell<HashMap<rils_frontend::ExprId, rils_value::FieldLookup>>,
    builtin_default_functions: RefCell<HashMap<call::BuiltinDefaultKey, Rc<UserFunction>>>,
    builtin_impl_functions: RefCell<HashMap<call::BuiltinImplKey, Rc<UserFunction>>>,
    frontend_semantics_verified: bool,
    frontend_verified_trait_impls: HashSet<rils_frontend::ImplId>,
    frontend_impl_ids: HashMap<Span, rils_frontend::ImplId>,
    pending_value_traits: HashSet<(String, String)>,
}

impl Default for Interpreter {
    fn default() -> Self {
        Self::new()
    }
}

impl Interpreter {
    pub fn new() -> Self {
        let prelude = Environment::global();
        install_builtins(&prelude);
        let globals = Environment::root_with_parent(prelude);
        Self {
            globals,
            installed_host_types: rils_host::HostContract::new(),
            steps: 0,
            limits: crate::ExecutionLimits::default(),
            function_depth: 0,
            pending_return: None,
            pending_loop_flow: None,
            pending_exit_code: None,
            output_handler: crate::output::default_output_handler(),
            error_output_handler: crate::output::default_error_output_handler(),
            host_value_formatter: None,
            env: rils_execution::EnvConfig::default(),
            std_permissions: rils_project::StdPermissions::AllowAll,
            semantic_expression_ids: None,
            semantic_pattern_ids: None,
            typeck_results: None,
            field_lookups: RefCell::default(),
            builtin_default_functions: RefCell::new(HashMap::new()),
            builtin_impl_functions: RefCell::new(HashMap::new()),
            frontend_semantics_verified: false,
            frontend_verified_trait_impls: HashSet::new(),
            frontend_impl_ids: HashMap::new(),
            pending_value_traits: HashSet::new(),
        }
    }

    pub fn set_max_steps(&mut self, max_steps: usize) {
        self.limits.max_steps = max_steps;
    }

    pub fn set_max_call_depth(&mut self, max_call_depth: usize) {
        self.limits.max_call_depth = max_call_depth;
    }

    pub fn set_execution_limits(&mut self, limits: crate::ExecutionLimits) {
        self.limits = limits;
    }

    pub fn set_args(&mut self, args: Vec<String>) {
        self.env.args = Some(Rc::from(args));
    }

    pub fn clear_args(&mut self) {
        self.env.args = None;
    }

    pub fn set_env_vars(&mut self, vars: std::collections::BTreeMap<String, String>) {
        self.env.vars = Some(Rc::new(vars));
    }

    pub fn clear_env_vars(&mut self) {
        self.env.vars = None;
    }

    pub fn set_std_permissions(&mut self, permissions: rils_project::StdPermissions) {
        self.std_permissions = permissions;
    }

    pub fn std_permissions(&self) -> &rils_project::StdPermissions {
        &self.std_permissions
    }

    pub fn take_pending_exit_code(&mut self) -> Option<i32> {
        self.pending_exit_code.take()
    }

    pub(super) fn native_error(
        &mut self,
        symbol: &str,
        message: String,
        span: Span,
    ) -> RuntimeError {
        if matches!(symbol, "std::process::exit" | "std::process::abort")
            && let Some(code) = rils_execution::decode_exit_error(&message)
        {
            self.pending_exit_code = Some(code);
            return RuntimeError::new(format!("process exited with status code {code}"), span);
        }
        RuntimeError::new(message, span)
    }

    pub(super) fn check_std_capability(
        &self,
        symbol: &str,
        span: Span,
    ) -> Result<(), RuntimeError> {
        let Some(capability) = rils_builtins::native_symbol_capability(symbol) else {
            return Ok(());
        };
        if capability.starts_with("std::") && !self.std_permissions.allows(capability) {
            return Err(RuntimeError::new(
                format!("capability `{capability}` required by `{symbol}` is not authorized"),
                span,
            ));
        }
        Ok(())
    }

    pub(crate) fn set_output_handler(&mut self, handler: Rc<crate::OutputHandler>) {
        self.output_handler = handler;
    }

    pub(crate) fn set_error_output_handler(&mut self, handler: Rc<crate::OutputHandler>) {
        self.error_output_handler = handler;
    }

    pub(crate) fn set_host_value_formatter(
        &mut self,
        formatter: Option<Rc<crate::HostValueFormatter>>,
    ) {
        self.host_value_formatter = formatter;
    }

    pub(crate) fn register_native_function(
        &mut self,
        binding_name: &'static str,
        name: &'static str,
        min_arity: usize,
        max_arity: usize,
        function: fn(&[Value]) -> Result<Value, String>,
    ) -> Result<(), String> {
        if self.globals.borrow().get(binding_name).is_some() {
            return Err(format!(
                "native function `{binding_name}` is already registered"
            ));
        }
        self.globals.borrow_mut().define(
            binding_name,
            Value::from_callable(Rc::new(NativeFunction {
                binding_name,
                name,
                min_arity,
                max_arity,
                signature: None,
                body: NativeFunctionBody::Rust(function),
            })),
            false,
            None,
        );
        Ok(())
    }

    pub(crate) fn register_host_module(&mut self, path: &[String]) -> Result<(), String> {
        self.host_module_environment(path).map(|_| ())
    }

    pub(crate) fn register_host_function(
        &mut self,
        module_path: &[String],
        name: String,
        min_arity: usize,
        max_arity: usize,
        signature: Option<FunctionSignature>,
        function: Rc<crate::native_type::BorrowedHostFunctionHandler>,
    ) -> Result<(), String> {
        if min_arity > max_arity {
            return Err("host function minimum arity cannot exceed maximum arity".into());
        }
        let environment = self.host_module_environment(module_path)?;
        if environment.borrow().get(&name).is_some() {
            return Err(format!("name `{name}` is already registered"));
        }
        environment.borrow_mut().define(
            name.clone(),
            Value::from_callable(Rc::new(HostFunction {
                name: name.clone(),
                min_arity,
                max_arity,
                signature,
                function: Rc::new(move |arguments| function(&arguments)),
            })),
            false,
            None,
        );
        if let Some(module) = self.host_module(module_path)? {
            module.public.borrow_mut().insert(name);
        }
        Ok(())
    }

    pub(crate) fn register_host_type(
        &mut self,
        module_path: &[String],
        name: String,
    ) -> Result<Rc<HostType>, String> {
        let environment = self.host_module_environment(module_path)?;
        if environment.borrow().get(&name).is_some() {
            return Err(format!("name `{name}` is already registered"));
        }
        let definition = Rc::new(HostType {
            name: environment.borrow().qualified_type_name(&name),
            base_types: Default::default(),
            copy: false,
            methods: RefCell::new(Default::default()),
        });
        environment.borrow_mut().define(
            name.clone(),
            crate::value::Declaration::HostType(definition.clone()),
            false,
            None,
        );
        if let Some(module) = self.host_module(module_path)? {
            module.public.borrow_mut().insert(name);
        }
        Ok(definition)
    }

    fn host_module_environment(&mut self, path: &[String]) -> Result<EnvironmentRef, String> {
        let mut environment = self.globals.clone();
        let mut parent_module: Option<Rc<ModuleValue>> = None;
        for segment in path {
            let existing = environment.borrow().binding(segment);
            let module = match existing {
                Some(crate::value::Binding::Declaration(crate::value::Declaration::Module(
                    module,
                ))) => module,
                Some(value) => {
                    return Err(format!(
                        "cannot register module `{segment}` over {}",
                        value.type_name()
                    ));
                }
                None => {
                    let members = Environment::named_module_child(environment.clone(), segment);
                    let module = Rc::new(ModuleValue {
                        name: segment.clone(),
                        members,
                        public: RefCell::new(Default::default()),
                    });
                    environment.borrow_mut().define(
                        segment.clone(),
                        crate::value::Declaration::Module(module.clone()),
                        false,
                        None,
                    );
                    if let Some(parent) = &parent_module {
                        parent.public.borrow_mut().insert(segment.clone());
                    }
                    module
                }
            };
            environment = module.members.clone();
            parent_module = Some(module);
        }
        Ok(environment)
    }

    fn host_module(&self, path: &[String]) -> Result<Option<Rc<ModuleValue>>, String> {
        let mut environment = self.globals.clone();
        let mut current = None;
        for segment in path {
            let Some(crate::value::Declaration::Module(module)) =
                environment.borrow().get_declaration(segment)
            else {
                return Err(format!("module `{segment}` is not registered"));
            };
            environment = module.members.clone();
            current = Some(module);
        }
        Ok(current)
    }

    pub(crate) fn execute_with_analysis(
        &mut self,
        program: &Program,
        analysis: &rils_frontend::analysis::DocumentAnalysis,
    ) -> Result<Value, RuntimeError> {
        if let Some(error) = analysis
            .impl_coherence_diagnostics
            .first()
            .or_else(|| analysis.data_diagnostics.first())
            .or_else(|| analysis.pattern_diagnostics.first())
            .or_else(|| analysis.ownership_diagnostics.first())
            .or_else(|| analysis.visibility_diagnostics.first())
            .or_else(|| analysis.generic_type_diagnostics.first())
            .or_else(|| analysis.callable_diagnostics.first())
            .or_else(|| analysis.layout_diagnostics.first())
            .or_else(|| analysis.checked_type_diagnostics.first())
        {
            return Err(RuntimeError::new(error.message.clone(), error.span));
        }
        self.check_root_type_names(&program.statements)?;
        self.globals.borrow().set_declaration_types(
            rils_frontend::semantic::DeclarationTypeResolver::from_programs([(&[][..], program)]),
        );
        self.field_lookups.get_mut().clear();
        self.semantic_expression_ids = Some(Rc::new(
            rils_frontend::semantic::ExpressionIdentityMap::allocate(
                program,
                crate::SourceId::UNKNOWN,
            ),
        ));
        self.semantic_pattern_ids = Some(Rc::new(
            rils_frontend::semantic::PatternIdentityMap::allocate(
                program,
                crate::SourceId::UNKNOWN,
            ),
        ));
        self.typeck_results = Some(Rc::new(analysis.typeck_results.clone()));
        let env = self.env.clone();
        let result = rils_execution::with_env_config(&env, || {
            self.execute_inner(program, &analysis.module_imports)
        });
        self.semantic_expression_ids = None;
        self.semantic_pattern_ids = None;
        self.typeck_results = None;
        result
    }

    pub(crate) fn execute_project_with_analysis(
        &mut self,
        syntax: &rils_frontend::ProjectSyntax,
        graph: &rils_frontend::ModuleGraph,
        analysis: &rils_frontend::analysis::DocumentAnalysis,
        entry: rils_frontend::DefId,
    ) -> Result<Value, RuntimeError> {
        let programs = syntax
            .roots()
            .map(|program| (Vec::<String>::new(), program))
            .chain(syntax.modules().map(|(id, program)| {
                let path = graph
                    .module(id)
                    .map(|module| {
                        module
                            .path
                            .split("::")
                            .filter(|segment| !segment.is_empty())
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                (path, program)
            }))
            .collect::<Vec<_>>();
        for program in syntax.roots() {
            self.check_root_type_names(&program.statements)?;
        }
        self.globals.borrow().set_declaration_types(
            rils_frontend::semantic::DeclarationTypeResolver::from_project_programs(
                programs
                    .iter()
                    .map(|(path, program)| (path.as_slice(), *program)),
                graph,
            ),
        );
        let mut expression_ids = rils_frontend::semantic::ExpressionIdentityMap::default();
        let mut pattern_ids = rils_frontend::semantic::PatternIdentityMap::default();
        for program in syntax.roots() {
            expression_ids.extend(rils_frontend::semantic::ExpressionIdentityMap::allocate(
                program,
                crate::SourceId::UNKNOWN,
            ));
            pattern_ids.extend(rils_frontend::semantic::PatternIdentityMap::allocate(
                program,
                crate::SourceId::UNKNOWN,
            ));
        }
        for (module, program) in syntax.modules() {
            let source = graph
                .module(module)
                .and_then(|module| module.source)
                .unwrap_or(crate::SourceId::UNKNOWN);
            expression_ids.extend(rils_frontend::semantic::ExpressionIdentityMap::allocate(
                program, source,
            ));
            pattern_ids.extend(rils_frontend::semantic::PatternIdentityMap::allocate(
                program, source,
            ));
        }
        self.field_lookups.get_mut().clear();
        self.semantic_expression_ids = Some(Rc::new(expression_ids));
        self.semantic_pattern_ids = Some(Rc::new(pattern_ids));
        self.typeck_results = Some(Rc::new(analysis.typeck_results.clone()));
        let previous_semantics_verified =
            std::mem::replace(&mut self.frontend_semantics_verified, true);
        let previous_verified_trait_impls = std::mem::replace(
            &mut self.frontend_verified_trait_impls,
            analysis.verified_trait_impls.iter().copied().collect(),
        );
        let previous_impl_ids = std::mem::replace(
            &mut self.frontend_impl_ids,
            analysis.def_map.impls().collect(),
        );

        let env = self.env.clone();
        let result = rils_execution::with_env_config(&env, || {
            self.steps = 0;
            self.pending_return = None;
            self.pending_loop_flow = None;
            let modules =
                self.initialize_project_modules(syntax, graph, &analysis.module_imports)?;
            let definition = analysis.def_map.definition(entry).ok_or_else(|| {
                RuntimeError::new("project entry definition is missing", Span::default())
            })?;
            let module_path = match definition.container.as_ref() {
                Some(rils_frontend::SymbolContainer::Module(path)) => path.as_str(),
                _ => "",
            };
            let environment = graph
                .module_by_path(module_path)
                .and_then(|module| modules.get(&module.id))
                .map(|module| module.members.clone())
                .unwrap_or_else(|| self.globals.clone());
            let main = environment.borrow().get(&definition.name).ok_or_else(|| {
                RuntimeError::new("project entry function is not initialized", definition.span)
            })?;
            self.call(main, &[], definition.span)
        });

        self.semantic_expression_ids = None;
        self.semantic_pattern_ids = None;
        self.typeck_results = None;
        self.frontend_semantics_verified = previous_semantics_verified;
        self.frontend_verified_trait_impls = previous_verified_trait_impls;
        self.frontend_impl_ids = previous_impl_ids;
        result
    }

    fn execute_inner(
        &mut self,
        program: &Program,
        imports: &rils_frontend::analysis::ModuleImports,
    ) -> Result<Value, RuntimeError> {
        self.steps = 0;
        self.pending_return = None;
        self.pending_loop_flow = None;
        let globals = self.globals.clone();
        let mut prepared = self.prepare_module(&program.statements, &globals)?;
        Self::link_module_imports(&program.statements, &globals, None, &mut prepared, imports)?;
        match self.run_statements(&program.statements, globals, Some(&mut prepared))? {
            Flow::Value(value) => Ok(value),
            Flow::Return(_) => Err(RuntimeError::new(
                "`return` can only be used inside a function",
                Span::default(),
            )),
            Flow::Break(_) | Flow::Continue => Err(RuntimeError::new(
                "loop control escaped its loop",
                Span::default(),
            )),
        }
    }
}
