pub mod hir;
pub mod incremental;
pub mod mir;

pub use incremental::{Fingerprint128, FunctionUnitCache, IncrementalLoweringStats};

pub use rils_frontend::{
    analyze_program_with_host_and_source_id_and_external_exports, analyze_with_host,
    analyze_with_host_and_source_id_and_external_exports,
};
pub use rils_host::{
    HOST_CONTRACT_ABI_VERSION, HOST_CONTRACT_HASH_ALGORITHM, HOST_INLINE_VALUE_MAX_BYTES,
    HOST_INLINE_VALUE_MAX_FIELDS, HOST_MANIFEST_FORMAT_VERSION, HOST_MANIFEST_HEADER_SIZE,
    HOST_MANIFEST_JSON_FORMAT_VERSION, HOST_MANIFEST_JSON_MAX_BYTES, HOST_MANIFEST_MAGIC,
    HOST_MANIFEST_MAX_BYTES, HOST_MANIFEST_MAX_ENUM_VARIANTS, HOST_MANIFEST_MAX_FUNCTIONS,
    HOST_MANIFEST_MAX_MODULES, HOST_MANIFEST_MAX_PARAMETERS, HOST_MANIFEST_MAX_TYPES, HostCallKind,
    HostContract, HostEnumDefinition, HostFunctionDeclaration, HostModuleDeclaration, HostReceiver,
    HostThreadAffinity, HostTypeDeclaration, HostTypeTransport, HostValueFieldType,
    HostValueLayout,
};

mod ast {
    pub(crate) use rils_frontend::ast::*;
}
mod bytecode {
    pub(crate) use crate::CompileError;
}
mod source {
    pub(crate) use rils_frontend::source::*;
}
mod types {
    pub(crate) use rils_frontend::types::*;
}

use std::{error::Error, fmt};

use rils_frontend::{
    ast::Program,
    source::{SourceFile, SourceId, Span},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompileError {
    pub message: String,
    pub span: Span,
    source_name: Option<String>,
    source: Option<String>,
}

impl CompileError {
    pub fn new(message: impl Into<String>, span: Span) -> Self {
        Self {
            message: message.into(),
            span,
            source_name: None,
            source: None,
        }
    }

    pub fn unsupported(message: impl Into<String>, span: Span) -> Self {
        Self::new(message, span)
    }

    pub fn with_source(
        mut self,
        source_name: impl Into<String>,
        source: impl Into<String>,
    ) -> Self {
        self.source_name = Some(source_name.into());
        self.source = Some(source.into());
        self
    }

    pub fn source_name(&self) -> Option<&str> {
        self.source_name.as_deref()
    }

    pub fn source_text(&self) -> Option<&str> {
        self.source.as_deref()
    }

    pub fn render(&self, source_name: &str, source: &str) -> String {
        let source_name = self.source_name().unwrap_or(source_name);
        let source = self.source_text().unwrap_or(source);
        rils_frontend::source::format_diagnostic(
            source_name,
            source,
            self.span,
            &format!("compile error: {}", self.message),
        )
    }
}

impl fmt::Display for CompileError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "compile error: {}", self.message)
    }
}

impl Error for CompileError {}

pub fn compile(source: &str) -> Result<mir::MirProgram, CompileError> {
    compile_with_host(source, &HostContract::new())
}

pub fn compile_with_host(
    source: &str,
    host: &HostContract,
) -> Result<mir::MirProgram, CompileError> {
    let tokens = rils_frontend::lexer::lex(source)
        .map_err(|error| CompileError::new(error.message, error.span))?;
    let program = rils_frontend::parser::parse(tokens)
        .map_err(|error| CompileError::new(error.message, error.span))?;
    compile_program_with_host(&program, host)
}

pub fn compile_program(program: &Program) -> Result<mir::MirProgram, CompileError> {
    compile_program_with_host(program, &HostContract::new())
}

pub fn compile_program_with_host(
    program: &Program,
    host: &HostContract,
) -> Result<mir::MirProgram, CompileError> {
    compile_program_with_host_and_sources(program, host, Vec::new())
}

pub fn compile_program_with_host_and_sources(
    program: &Program,
    host: &HostContract,
    sources: Vec<SourceFile>,
) -> Result<mir::MirProgram, CompileError> {
    compile_program_with_host_and_sources_and_entry(program, host, sources, None)
}

fn check_loaded_modules(statements: &[ast::Stmt]) -> Result<(), CompileError> {
    for statement in statements {
        if let ast::Stmt::Module {
            name,
            statements,
            span,
            ..
        } = statement
        {
            let statements = statements.as_ref().ok_or_else(|| {
                CompileError::unsupported(
                    format!(
                        "external module '{}' has not been loaded; use compile_file",
                        name
                    ),
                    *span,
                )
            })?;
            check_loaded_modules(statements)?;
        }
    }
    Ok(())
}

fn compile_program_with_host_and_sources_and_entry(
    program: &Program,
    host: &HostContract,
    mut sources: Vec<SourceFile>,
    entry: Option<(rils_frontend::SourceId, String)>,
) -> Result<mir::MirProgram, CompileError> {
    check_loaded_modules(&program.statements)?;
    let mut program = program.clone();
    rils_frontend::append_reachable_bytecode_builtin_impls(&mut program, &[], SourceId::UNKNOWN);
    let mut analysis = rils_frontend::analyze_program_with_host_and_source_id_and_external_exports(
        &program,
        SourceId::UNKNOWN,
        host,
        &std::collections::HashMap::new(),
    );
    if let Some(error) = analysis.host_type_resolutions.errors().first() {
        return Err(CompileError::new(error.message.clone(), error.span));
    }
    if let Some(diagnostic) = analysis.first_error() {
        return Err(CompileError::new(
            diagnostic.message.clone(),
            diagnostic.span,
        ));
    }
    if analysis.typeck_results.has_trait_default_calls() {
        rils_frontend::append_reachable_bytecode_trait_defaults(
            &mut program,
            &[],
            SourceId::UNKNOWN,
        );
        analysis = rils_frontend::analyze_program_with_host_and_source_id_and_external_exports(
            &program,
            SourceId::UNKNOWN,
            host,
            &std::collections::HashMap::new(),
        );
        if let Some(error) = analysis.host_type_resolutions.errors().first() {
            return Err(CompileError::new(error.message.clone(), error.span));
        }
        if let Some(diagnostic) = analysis.first_error() {
            return Err(CompileError::new(
                diagnostic.message.clone(),
                diagnostic.span,
            ));
        }
    }
    sources.extend(program.generated_sources.iter().cloned());
    let entry = entry
        .map(|(source, module_path)| {
            analysis
                .def_map
                .definitions()
                .find(|definition| {
                    definition.name == "main"
                        && definition.span.source == source
                        && definition.kind == rils_frontend::semantic::SymbolKind::Function
                        && definition.container
                            == Some(rils_frontend::SymbolContainer::Module(module_path.clone()))
                })
                .map(|definition| definition.id)
                .ok_or_else(|| {
                    CompileError::new(
                        "project entry definition was not preserved during analysis",
                        Span::default(),
                    )
                })
        })
        .transpose()?;
    mir::lower(hir::lower_with_host(
        &program, host, &analysis, sources, entry,
    )?)
}

pub fn compile_program_with_host_and_session(
    host: &HostContract,
    session: &rils_frontend::CompilationSession,
    project: rils_frontend::ProjectId,
) -> Result<mir::MirProgram, CompileError> {
    let Some(semantics) = session.project(project) else {
        return Err(CompileError::new(
            "compilation project is not registered in this session",
            Span::default(),
        ));
    };
    let syntax = session.project_syntax(project).ok_or_else(|| {
        CompileError::new(
            "compilation project has no registered syntax state",
            Span::default(),
        )
    })?;
    let original_analysis = session.project_analysis(project, host).ok_or_else(|| {
        CompileError::new(
            "compilation session has no current project analysis for this host contract",
            Span::default(),
        )
    })?;
    if let Some(error) = original_analysis.host_type_resolutions.errors().first() {
        return Err(CompileError::new(error.message.clone(), error.span));
    }
    if let Some(diagnostic) = original_analysis.first_error() {
        return Err(CompileError::new(
            diagnostic.message.clone(),
            diagnostic.span,
        ));
    }
    let mut syntax = syntax.clone();
    if syntax.roots().len() == 0 {
        syntax.push_root(Program {
            statements: Vec::new(),
            language_declaration_spans: Vec::new(),
            type_references: Vec::new(),
            macros: Vec::new(),
            generated_sources: Vec::new(),
        });
    }
    let analysis = {
        if let Some(root) = syntax.roots_mut().next() {
            rils_frontend::append_bytecode_builtin_impls(root, SourceId::UNKNOWN);
            if original_analysis.typeck_results.has_trait_default_calls() {
                rils_frontend::append_bytecode_trait_defaults(root, SourceId::UNKNOWN);
            }
        }
        for (module, unit) in syntax.modules_mut() {
            let Some(data) = semantics.module_graph().module(module) else {
                continue;
            };
            if data.path.is_empty() {
                continue;
            }
            let source = data.source.unwrap_or(SourceId::UNKNOWN);
            if original_analysis.typeck_results.has_trait_default_calls() {
                rils_frontend::append_bytecode_trait_defaults(unit, source);
            }
        }
        let analysis =
            rils_frontend::analyze_project_with_host(&syntax, semantics.module_graph(), host);
        if let Some(error) = analysis.host_type_resolutions.errors().first() {
            return Err(CompileError::new(error.message.clone(), error.span));
        }
        if let Some(diagnostic) = analysis.first_error() {
            return Err(CompileError::new(
                diagnostic.message.clone(),
                diagnostic.span,
            ));
        }
        analysis
    };
    let entry = rils_frontend::source_file::project_entry(semantics, &syntax, &analysis)
        .map_err(|e| CompileError::new(e.message, e.span))?;
    let mut sources = session.sources().source_files();
    sources.extend(syntax.root_program().generated_sources);
    sources.extend(
        syntax
            .modules()
            .flat_map(|(_, program)| program.generated_sources.iter().cloned()),
    );
    mir::lower(hir::lower_project_with_host(
        &syntax,
        semantics.module_graph(),
        host,
        &analysis,
        sources,
        entry,
    )?)
}

/// Incremental project compilation entrypoint that skips redundant second frontend analysis
/// when bytecode builtin impls are already installed and no trait defaults are called, and
/// reuses cached per-function MIR units across builds.
pub fn compile_program_with_host_and_session_incremental(
    host: &HostContract,
    session: &mut rils_frontend::CompilationSession,
    project: rils_frontend::ProjectId,
    unit_cache: Option<&mut FunctionUnitCache>,
) -> Result<(mir::MirProgram, IncrementalLoweringStats), CompileError> {
    let original_analysis = session
        .project_analysis(project, host)
        .ok_or_else(|| {
            CompileError::new(
                "compilation session has no current project analysis for this host contract",
                Span::default(),
            )
        })?
        .clone();
    if let Some(error) = original_analysis.host_type_resolutions.errors().first() {
        return Err(CompileError::new(error.message.clone(), error.span));
    }
    if let Some(diagnostic) = original_analysis.first_error() {
        return Err(CompileError::new(
            diagnostic.message.clone(),
            diagnostic.span,
        ));
    }

    let needs_trait_defaults = original_analysis.typeck_results.has_trait_default_calls();
    let mut syntax = session
        .project_syntax(project)
        .ok_or_else(|| {
            CompileError::new(
                "compilation project has no registered syntax state",
                Span::default(),
            )
        })?
        .clone();
    let mut syntax_mutated = false;
    if syntax.roots().len() == 0 {
        syntax.push_root(Program {
            statements: Vec::new(),
            language_declaration_spans: Vec::new(),
            type_references: Vec::new(),
            macros: Vec::new(),
            generated_sources: Vec::new(),
        });
    }
    if let Some(root) = syntax.roots_mut().next() {
        let before = root.statements.len();
        rils_frontend::append_bytecode_builtin_impls(root, SourceId::UNKNOWN);
        if root.statements.len() != before {
            syntax_mutated = true;
        }
        if needs_trait_defaults {
            let before_td = root.statements.len();
            rils_frontend::append_bytecode_trait_defaults(root, SourceId::UNKNOWN);
            if root.statements.len() != before_td {
                syntax_mutated = true;
            }
        }
    }
    if needs_trait_defaults {
        let module_sources: Vec<(rils_frontend::ModuleId, SourceId, bool)> = session
            .project(project)
            .ok_or_else(|| {
                CompileError::new(
                    "compilation project is not registered in this session",
                    Span::default(),
                )
            })?
            .module_graph()
            .modules()
            .map(|module| {
                (
                    module.id,
                    module.source.unwrap_or(SourceId::UNKNOWN),
                    module.path.is_empty(),
                )
            })
            .collect();
        let source_by_module: std::collections::HashMap<_, _> = module_sources
            .into_iter()
            .map(|(id, source, is_root)| (id, (source, is_root)))
            .collect();
        for (module, unit) in syntax.modules_mut() {
            let (source, is_root) = source_by_module
                .get(&module)
                .copied()
                .unwrap_or((SourceId::UNKNOWN, false));
            if is_root {
                continue;
            }
            let before_td = unit.statements.len();
            rils_frontend::append_bytecode_trait_defaults(unit, source);
            if unit.statements.len() != before_td {
                syntax_mutated = true;
            }
        }
    }

    let analysis = if !syntax_mutated {
        // Fast path: builtin impls were already present during the initial cached analysis and
        // no trait default expansion was required — completely eliminate the second analysis!
        original_analysis
    } else {
        let analysis = session
            .analyze_bytecode_syntax_cached(project, &syntax, host)
            .ok_or_else(|| {
                CompileError::new(
                    "compilation project is not registered in this session",
                    Span::default(),
                )
            })?;
        if let Some(error) = analysis.host_type_resolutions.errors().first() {
            return Err(CompileError::new(error.message.clone(), error.span));
        }
        if let Some(diagnostic) = analysis.first_error() {
            return Err(CompileError::new(
                diagnostic.message.clone(),
                diagnostic.span,
            ));
        }
        analysis
    };

    let semantics = session.project(project).ok_or_else(|| {
        CompileError::new(
            "compilation project is not registered in this session",
            Span::default(),
        )
    })?;
    let entry = rils_frontend::source_file::project_entry(semantics, &syntax, &analysis)
        .map_err(|e| CompileError::new(e.message, e.span))?;
    let mut sources = session.sources().source_files();
    sources.extend(syntax.root_program().generated_sources);
    sources.extend(
        syntax
            .modules()
            .flat_map(|(_, program)| program.generated_sources.iter().cloned()),
    );
    hir::lower_project_to_mir_with_cache(
        &syntax,
        semantics.module_graph(),
        host,
        &analysis,
        sources,
        entry,
        unit_cache,
    )
}

#[cfg(test)]
#[path = "../tests/unit/compiler.rs"]
mod tests;
