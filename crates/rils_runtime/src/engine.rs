use std::{fs, path::Path, rc::Rc};

use rils_driver::{DriverError, ProjectSources};

use crate::{
    ExecutionLimits, FunctionSignature, HostContract, HostFormatSpec, NativeFunctionHandler,
    NativeTypeHandle, RilsError, Span, Type, Value,
    interpreter::{Interpreter, RuntimeError},
    lexer, macros, output, parser, token,
};

pub struct Engine {
    interpreter: Interpreter,
    native_macros: Vec<macros::NativeMacroDefinition>,
    std_permissions_overridden: bool,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        Self {
            interpreter: Interpreter::new(),
            native_macros: macros::STANDARD_NATIVE_MACROS.to_vec(),
            std_permissions_overridden: false,
        }
    }

    pub fn set_max_steps(&mut self, max_steps: usize) {
        self.interpreter.set_max_steps(max_steps);
    }

    pub fn set_max_call_depth(&mut self, max_call_depth: usize) {
        self.interpreter.set_max_call_depth(max_call_depth);
    }

    pub fn set_execution_limits(&mut self, limits: ExecutionLimits) {
        self.interpreter.set_execution_limits(limits);
    }

    pub fn set_output_handler<F>(&mut self, handler: F)
    where
        F: Fn(&str, bool) -> Result<(), String> + 'static,
    {
        self.interpreter.set_output_handler(Rc::new(handler));
    }

    pub fn reset_output_handler(&mut self) {
        self.interpreter
            .set_output_handler(output::default_output_handler());
    }

    pub fn set_error_output_handler<F>(&mut self, handler: F)
    where
        F: Fn(&str, bool) -> Result<(), String> + 'static,
    {
        self.interpreter.set_error_output_handler(Rc::new(handler));
    }

    pub fn reset_error_output_handler(&mut self) {
        self.interpreter
            .set_error_output_handler(output::default_error_output_handler());
    }

    pub fn set_host_value_formatter<F>(&mut self, formatter: F)
    where
        F: Fn(&Value, HostFormatSpec) -> Result<Option<String>, String> + 'static,
    {
        self.interpreter
            .set_host_value_formatter(Some(Rc::new(formatter)));
    }

    pub fn reset_host_value_formatter(&mut self) {
        self.interpreter.set_host_value_formatter(None);
    }

    pub fn set_args<I, S>(&mut self, args: I)
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.interpreter
            .set_args(args.into_iter().map(Into::into).collect());
    }

    pub fn clear_args(&mut self) {
        self.interpreter.clear_args();
    }

    pub fn set_env_vars<I, K, V>(&mut self, vars: I)
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        self.interpreter.set_env_vars(
            vars.into_iter()
                .map(|(key, value)| (key.into(), value.into()))
                .collect(),
        );
    }

    pub fn clear_env_vars(&mut self) {
        self.interpreter.clear_env_vars();
    }

    /// Explicitly configures which `std::*` capabilities scripts executed by this engine may use.
    ///
    /// Explicit permissions override any `[permissions]` table declared in `rils.toml`.
    pub fn set_std_permissions(&mut self, permissions: rils_project::StdPermissions) {
        self.std_permissions_overridden = true;
        self.interpreter.set_std_permissions(permissions);
    }

    /// Clears any explicit permission override, restoring the default (`AllowAll`, or the
    /// project's `[permissions]` table when running via `eval_file`).
    pub fn clear_std_permissions(&mut self) {
        self.std_permissions_overridden = false;
        self.interpreter
            .set_std_permissions(rils_project::StdPermissions::AllowAll);
    }

    pub fn std_permissions(&self) -> &rils_project::StdPermissions {
        self.interpreter.std_permissions()
    }

    pub fn register_module(&mut self, path: &str) -> Result<(), String> {
        self.interpreter
            .register_host_module(&parse_module_path(path)?)
    }

    pub fn register_module_function<F>(
        &mut self,
        module_path: &str,
        name: &str,
        min_arity: usize,
        max_arity: usize,
        function: F,
    ) -> Result<(), String>
    where
        F: Fn(&[Value]) -> Result<Value, String> + 'static,
    {
        let module_path = parse_module_path(module_path)?;
        validate_identifier(name, "function")?;
        self.interpreter.register_host_function(
            &module_path,
            name.into(),
            min_arity,
            max_arity,
            None,
            Rc::new(function),
        )
    }

    pub fn register_module_typed_function<F>(
        &mut self,
        module_path: &str,
        name: &str,
        parameters: Vec<Type>,
        return_type: Type,
        function: F,
    ) -> Result<(), String>
    where
        F: Fn(&[Value]) -> Result<Value, String> + 'static,
    {
        let module_path = parse_module_path(module_path)?;
        validate_identifier(name, "function")?;
        let arity = parameters.len();
        self.interpreter.register_host_function(
            &module_path,
            name.into(),
            arity,
            arity,
            Some(FunctionSignature::fixed(parameters, return_type)),
            Rc::new(function),
        )
    }

    pub fn register_native_type(
        &mut self,
        module_path: &str,
        name: &str,
    ) -> Result<NativeTypeHandle, String> {
        let module_path = parse_module_path(module_path)?;
        validate_identifier(name, "type")?;
        self.interpreter
            .register_host_type(&module_path, name.into())
            .map(|definition| NativeTypeHandle { definition })
    }

    /// Install manifest type declarations for native storage composition.
    /// Register callable handlers with `register_module_typed_function`.
    pub fn register_host_contract_types(&mut self, contract: &HostContract) -> Result<(), String> {
        self.interpreter.register_host_contract_types(contract)
    }

    pub fn register_native_macro(
        &mut self,
        macro_name: &'static str,
        native_name: &'static str,
        min_arity: usize,
        max_arity: usize,
        function: NativeFunctionHandler,
    ) -> Result<(), String> {
        if min_arity > max_arity {
            return Err("native macro minimum arity cannot exceed its maximum arity".into());
        }
        let name_tokens = lexer::lex(macro_name).map_err(|error| error.message)?;
        if !matches!(
            name_tokens.as_slice(),
            [token::Token { kind: token::TokenKind::Identifier(name), .. }] if name == macro_name
        ) {
            return Err(format!("`{macro_name}` is not a valid macro name"));
        }
        if self
            .native_macros
            .iter()
            .any(|definition| definition.name == macro_name)
        {
            return Err(format!("native macro `{macro_name}` is already registered"));
        }
        self.interpreter.register_native_function(
            native_name,
            macro_name,
            min_arity,
            max_arity,
            function,
        )?;
        self.native_macros.push(macros::NativeMacroDefinition {
            name: macro_name,
            target: native_name,
            kind: macros::BuiltinMacroKind::Forward,
            min_arity,
            max_arity,
            format: None,
        });
        Ok(())
    }

    pub fn eval(&mut self, source: &str) -> Result<rils_execution::RilsValue, RilsError> {
        self.eval_value(source).map(rils_execution::RilsValue::new)
    }

    fn map_runtime_error(&mut self, error: RuntimeError) -> RilsError {
        if let Some(code) = self.interpreter.take_pending_exit_code() {
            RilsError::Exit {
                code,
                span: error.span,
            }
        } else {
            RilsError::Runtime(error)
        }
    }

    #[doc(hidden)]
    pub fn eval_value(&mut self, source: &str) -> Result<Value, RilsError> {
        self.interpreter.take_pending_exit_code();
        let tokens = lexer::lex(source).map_err(RilsError::Lex)?;
        let program = parser::parse_with_native_macros(tokens, &self.native_macros)
            .map_err(RilsError::Parse)?;
        let analysis = self.interpreter.analyze_program(&program);
        self.interpreter
            .execute_with_analysis(&program, &analysis)
            .map_err(|error| self.map_runtime_error(error))
    }

    pub fn eval_file(
        &mut self,
        path: impl AsRef<Path>,
    ) -> Result<rils_execution::RilsValue, RilsError> {
        self.eval_file_value(path)
            .map(rils_execution::RilsValue::new)
    }

    /// Formats `value` using `core::fmt::Debug`, invoking any script `Debug`
    /// implementation loaded in this engine and falling back to native
    /// structural debug formatting.
    pub fn format_debug(&mut self, value: &rils_execution::RilsValue) -> Result<String, RilsError> {
        self.interpreter
            .format_debug(value.as_inner_value())
            .map_err(RilsError::Runtime)
    }

    #[doc(hidden)]
    pub fn eval_file_value(&mut self, path: impl AsRef<Path>) -> Result<Value, RilsError> {
        let path = path.as_ref();
        let mut sources = ProjectSources::default();
        let result = self.eval_project_file(path, &mut sources);
        result.map_err(|error| locate_rils_error(error, &sources))
    }

    fn eval_project_file(
        &mut self,
        path: &Path,
        sources: &mut ProjectSources,
    ) -> Result<Value, RilsError> {
        let project = rils_driver::discover_entry_project(path)
            .map_err(|error| runtime_message(error.to_string(), Span::default()))?;
        sources.register_project(&project);
        let source = fs::read_to_string(path).map_err(|error| {
            runtime_message(
                format!("failed to load module `{}`: {error}", path.display()),
                Span::default(),
            )
        })?;
        let source_id = sources.register_source(path, &source);
        if project.manifest_path().is_some() {
            sources.set_entry_source(source_id);
        }
        let mut program = sources.parse(source_id, &self.native_macros)?;
        rils_driver::load_file_modules(
            &mut program,
            path,
            &project,
            &self.native_macros,
            sources,
            true,
        )
        .map_err(driver_error_to_rils)?;
        let previous_permissions = if !self.std_permissions_overridden {
            let previous = self.interpreter.std_permissions().clone();
            self.interpreter
                .set_std_permissions(project.std_permissions().clone());
            Some(previous)
        } else {
            None
        };
        self.interpreter.take_pending_exit_code();
        let result = if project.manifest_path().is_some() {
            execute_project(sources, &mut self.interpreter)
                .map_err(|error| self.map_runtime_error(error))
        } else {
            let program = sources.prepared_root_program();
            let analysis = self.interpreter.analyze_program(&program);
            self.interpreter
                .execute_with_analysis(&program, &analysis)
                .map_err(|error| self.map_runtime_error(error))
        };
        if let Some(previous) = previous_permissions {
            self.interpreter.set_std_permissions(previous);
        }
        result
    }
}

pub fn eval(source: &str) -> Result<rils_execution::RilsValue, RilsError> {
    Engine::new().eval(source)
}

#[doc(hidden)]
pub fn eval_value(source: &str) -> Result<Value, RilsError> {
    Engine::new().eval_value(source)
}

fn execute_project(
    sources: &mut ProjectSources,
    interpreter: &mut Interpreter,
) -> Result<Value, RuntimeError> {
    let host = &interpreter.installed_host_types;
    sources.analyze_project(host);
    let project = sources.project_id();
    let session = sources.session();
    let semantics = session.project(project).expect("registered project");
    let syntax = session.project_syntax(project).expect("registered syntax");
    let analysis = session
        .project_analysis(project, host)
        .expect("stored project analysis");
    if let Some(diagnostic) = analysis.first_error() {
        return Err(RuntimeError::new(
            diagnostic.message.clone(),
            diagnostic.span,
        ));
    }
    let entry = rils_frontend::source_file::project_entry(semantics, syntax, analysis)
        .map_err(|e| RuntimeError::new(e.message, e.span))?
        .ok_or_else(|| RuntimeError::new("no execution entry was selected", Span::default()))?;
    interpreter.execute_project_with_analysis(syntax, semantics.module_graph(), analysis, entry)
}

fn locate_rils_error(error: RilsError, sources: &ProjectSources) -> RilsError {
    if matches!(error, RilsError::Located { .. }) {
        return error;
    }
    let Some((source_name, source)) = sources.location(error.span().source) else {
        return error;
    };
    RilsError::Located {
        error: Box::new(error),
        source_name: source_name.into(),
        source: source.into(),
    }
}

fn driver_error_to_rils(error: DriverError) -> RilsError {
    match error {
        DriverError::Frontend(error) => error.into(),
        DriverError::Message { message, span } => runtime_message(message, span),
    }
}

fn runtime_message(message: String, span: Span) -> RilsError {
    RilsError::Runtime(RuntimeError::new(message, span))
}

fn parse_module_path(path: &str) -> Result<Vec<String>, String> {
    if path.is_empty() {
        return Ok(Vec::new());
    }
    path.split("::")
        .map(|segment| {
            is_identifier(segment)
                .then(|| segment.to_string())
                .ok_or_else(|| format!("`{path}` is not a valid module path"))
        })
        .collect()
}

fn validate_identifier(name: &str, kind: &str) -> Result<(), String> {
    is_identifier(name)
        .then_some(())
        .ok_or_else(|| format!("`{name}` is not a valid {kind} name"))
}

pub(crate) fn is_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|ch| ch == '_' || ch.is_alphabetic())
        && chars.all(|ch| ch == '_' || ch.is_alphanumeric())
}
