mod associated;
mod collector;
mod default_scope;
mod derive_fields;
mod details;
mod inlay;
pub use inlay::{InlayTypeLink, InlayTypeTarget};
mod documents;
mod member_completion;
mod method_hover;
mod native_method;
pub use native_method::NativeMethod;
mod patterns;
mod result;
mod scope;
mod symbols;
mod types;
mod visitor;
pub use result::{
    AnalysisDiagnostic, DiagnosticSeverity, DocumentAnalysis, ExternalFunction,
    ExternalModuleExport, ExternalTypeField, ImportedDeclaration, InlayTypeHint, ModuleImports,
    SymbolOccurrence,
};
pub use scope::VisibleName;

pub use details::field_detail;
use details::*;
pub(crate) use details::{
    associated_type_detail, function_detail, impl_method_detail, member_name_span, trait_detail,
    trait_method_detail,
};
pub(crate) use details::{declared_field_detail, enum_variant_declaration};
pub(crate) use method_hover::MethodDispatch;
pub use method_hover::{MethodHover, SelectedMethod};

use std::collections::{HashMap, HashSet};

use crate::{
    FrontendError,
    ast::{
        AssociatedType, Block, EnumVariant, Expr, GenericParameter, ImplMethod, Parameter, Pattern,
        Program, Stmt, TraitMethod, Visibility,
    },
    source::{SourceId, Span, SymbolId},
    type_inference,
    types::{FunctionSignature, Type},
};

#[path = "analysis/imports.rs"]
mod imports;

pub use crate::semantic::{SymbolContainer, SymbolKind};
use imports::{ModuleExport, collect_module_exports};

#[cfg(test)]
thread_local! {
    pub(crate) static ANALYZED_SOURCES: std::cell::RefCell<Vec<SourceId>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[derive(Clone)]
struct Definition {
    canonical_path: Option<String>,
    span: Option<Span>,
    id: Option<SymbolId>,
    external_function: Option<ExternalFunction>,
    kind: SymbolKind,
    container: Option<SymbolContainer>,
}

impl Definition {
    /// Native traits have no source span. Their catalog path survives import aliases.
    fn native_trait_type(&self) -> Option<Type> {
        if self.kind != SymbolKind::Trait || self.span.is_some() {
            return None;
        }
        self.canonical_path.as_deref().map(Type::named)
    }
}

#[derive(Clone)]
struct InherentMethod {
    owner: String,
    span: Span,
    detail: String,
}

#[derive(Clone)]
struct EnumVariantSymbol {
    span: Option<Span>,
    detail: String,
    owner: String,
}

#[derive(Clone)]
struct StructFieldSymbol {
    visibility: Option<Visibility>,
    span: Span,
    ty: Type,
    owner: String,
}

fn callable_detail(name: &str, ty: &Type) -> String {
    let Type::Function {
        parameters: Some(parameters),
        return_type,
    } = ty
    else {
        return format!("fn {name}: {ty}");
    };
    let parameters = parameters
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    format!("fn {name}({parameters}) -> {return_type}")
}

#[doc(hidden)]
pub fn analyze_program(program: &Program) -> DocumentAnalysis {
    analyze_program_with_host_functions(program, &HashMap::new())
}

#[doc(hidden)]
pub fn analyze_program_with_host_functions(
    program: &Program,
    host_functions: &HashMap<String, FunctionSignature>,
) -> DocumentAnalysis {
    analyze_program_with_host_declarations(program, host_functions, &HashSet::new())
}

#[doc(hidden)]
pub fn analyze_program_with_host_declarations(
    program: &Program,
    host_functions: &HashMap<String, FunctionSignature>,
    host_types: &HashSet<String>,
) -> DocumentAnalysis {
    analyze_program_with_declarations(program, host_functions, host_types, None)
}

/// Analyze a new evaluation against the declarations already held by its session.
#[doc(hidden)]
pub fn analyze_program_with_declarations(
    program: &Program,
    host_functions: &HashMap<String, FunctionSignature>,
    host_types: &HashSet<String>,
    declarations: Option<&crate::semantic::DeclarationTypeResolver>,
) -> DocumentAnalysis {
    analyze_session_program(program, host_functions, host_types, declarations, None)
}

/// Include installed manifest types when resolving patterns in a persistent interpreter.
#[doc(hidden)]
pub fn analyze_session_program(
    program: &Program,
    host_functions: &HashMap<String, FunctionSignature>,
    host_types: &HashSet<String>,
    declarations: Option<&crate::semantic::DeclarationTypeResolver>,
    host_contract: Option<&rils_host::HostContract>,
) -> DocumentAnalysis {
    let host_type_resolutions = crate::resolve_host_types(program, SourceId::UNKNOWN, host_types);
    let resolution_errors = host_type_resolutions.errors().to_vec();
    let mut analysis = Analyzer::new(AnalyzerInput {
        source_id: SourceId::UNKNOWN,
        host_functions,
        host_types,
        program,
        external_exports: &HashMap::new(),
        module_path: &[],
        host_type_resolutions: &host_type_resolutions,
        host_contract,
        declaration_types: declarations,
    })
    .analyze(program, program, &host_type_resolutions);
    analysis.inlay_hints.retain(|hint| {
        !program
            .generated_sources
            .iter()
            .any(|source| source.id == hint.span.source)
    });
    analysis.host_type_resolutions = host_type_resolutions;
    append_host_type_resolution_errors(&mut analysis, resolution_errors);
    analysis
}

pub fn analyze(source: &str) -> Result<DocumentAnalysis, FrontendError> {
    analyze_with_host_functions(source, &HashMap::new())
}

#[doc(hidden)]
pub fn analyze_with_host_functions(
    source: &str,
    host_functions: &HashMap<String, FunctionSignature>,
) -> Result<DocumentAnalysis, FrontendError> {
    analyze_with_host_declarations(source, host_functions, &HashSet::new())
}

#[doc(hidden)]
pub fn analyze_with_host_declarations(
    source: &str,
    host_functions: &HashMap<String, FunctionSignature>,
    host_types: &HashSet<String>,
) -> Result<DocumentAnalysis, FrontendError> {
    analyze_with_source_id_and_external_exports_and_host_types(
        source,
        SourceId::UNKNOWN,
        host_functions,
        host_types,
        &HashMap::new(),
    )
}

pub fn analyze_with_source_id(
    source: &str,
    source_id: SourceId,
    host_functions: &HashMap<String, FunctionSignature>,
) -> Result<DocumentAnalysis, FrontendError> {
    analyze_with_source_id_and_external_exports(source, source_id, host_functions, &HashMap::new())
}

/// Analyze a document with public declarations supplied by other project files.
pub fn analyze_with_source_id_and_external_exports(
    source: &str,
    source_id: SourceId,
    host_functions: &HashMap<String, FunctionSignature>,
    external_exports: &HashMap<String, Vec<ExternalModuleExport>>,
) -> Result<DocumentAnalysis, FrontendError> {
    analyze_with_source_id_and_external_exports_and_host_types(
        source,
        source_id,
        host_functions,
        &HashSet::new(),
        external_exports,
    )
}

pub fn analyze_with_source_id_and_external_exports_and_host_types(
    source: &str,
    source_id: SourceId,
    host_functions: &HashMap<String, FunctionSignature>,
    host_types: &HashSet<String>,
    external_exports: &HashMap<String, Vec<ExternalModuleExport>>,
) -> Result<DocumentAnalysis, FrontendError> {
    let tokens = crate::lexer::lex_with_source_id(source, source_id).map_err(FrontendError::Lex)?;
    let program = crate::parser::parse(tokens).map_err(FrontendError::Parse)?;
    Ok(
        analyze_program_with_source_id_and_external_exports_and_host_types(
            &program,
            source_id,
            host_functions,
            host_types,
            external_exports,
        ),
    )
}

#[doc(hidden)]
pub fn analyze_program_with_source_id_and_external_exports_and_host_types(
    program: &Program,
    source_id: SourceId,
    host_functions: &HashMap<String, FunctionSignature>,
    host_types: &HashSet<String>,
    external_exports: &HashMap<String, Vec<ExternalModuleExport>>,
) -> DocumentAnalysis {
    analyze_program_in_module_with_external_exports_and_host_types(
        program,
        source_id,
        host_functions,
        host_types,
        external_exports,
        &[],
        ModuleAnalysisContext::default(),
    )
}

pub(crate) fn analyze_program_in_module_with_external_exports_and_host_types(
    program: &Program,
    source_id: SourceId,
    host_functions: &HashMap<String, FunctionSignature>,
    host_types: &HashSet<String>,
    external_exports: &HashMap<String, Vec<ExternalModuleExport>>,
    module_path: &[String],
    context: ModuleAnalysisContext<'_>,
) -> DocumentAnalysis {
    let host_type_resolutions = crate::resolve_host_types(program, source_id, host_types);
    let resolution_errors = host_type_resolutions.errors().to_vec();
    let mut analysis = Analyzer::new(AnalyzerInput {
        source_id,
        host_functions,
        host_types,
        program,
        external_exports,
        module_path,
        host_type_resolutions: &host_type_resolutions,
        host_contract: context.host_contract,
        declaration_types: context.declaration_types,
    })
    .analyze(program, program, &host_type_resolutions);
    analysis.inlay_hints.retain(|hint| {
        !program
            .generated_sources
            .iter()
            .any(|source| source.id == hint.span.source)
    });
    analysis.host_type_resolutions = host_type_resolutions;
    append_host_type_resolution_errors(&mut analysis, resolution_errors);
    analysis
}

fn append_host_type_resolution_errors(
    analysis: &mut DocumentAnalysis,
    errors: Vec<crate::HostTypeResolutionError>,
) {
    analysis.diagnostics.extend(
        errors
            .into_iter()
            .map(|error| AnalysisDiagnostic::error(error.message, error.span)),
    );
    analysis.sort_diagnostics();
}

struct Analyzer {
    source_id: SourceId,
    next_symbol: HashMap<SourceId, u32>,
    scopes: Vec<HashMap<String, Definition>>,
    module_scope_start: usize,
    module_path: Vec<String>,
    definition_modules: HashMap<Span, String>,
    module_exports: HashMap<String, Vec<ModuleExport>>,
    inherent_methods: HashMap<String, Vec<InherentMethod>>,
    enum_variants: HashMap<(String, String), EnumVariantSymbol>,
    struct_fields: HashMap<String, Vec<HashMap<String, StructFieldSymbol>>>,
    member_receivers: HashMap<Span, crate::ExprId>,
    expression_ids: crate::semantic::ExpressionIdentityMap,
    pattern_ids: crate::semantic::PatternIdentityMap,
    host_type_resolutions: crate::HostTypeResolutionResults,
    host_contract: Option<rils_host::HostContract>,
    declaration_types: crate::semantic::DeclarationTypeResolver,
    self_types: Vec<Option<String>>,
    derived_origins: HashSet<Span>,
    inside_derive: bool,
    self_type_references: HashMap<Span, String>,
    type_aliases: HashMap<Span, String>,
    host_functions: HashMap<String, FunctionSignature>,
    host_types: HashSet<String>,
    host_signature_types: HashSet<String>,
    result: DocumentAnalysis,
    owner_ids: crate::semantic::SemanticOwnerIds,
}

struct AnalyzerInput<'a> {
    source_id: SourceId,
    host_functions: &'a HashMap<String, FunctionSignature>,
    host_types: &'a HashSet<String>,
    program: &'a Program,
    external_exports: &'a HashMap<String, Vec<ExternalModuleExport>>,
    module_path: &'a [String],
    host_type_resolutions: &'a crate::HostTypeResolutionResults,
    host_contract: Option<&'a rils_host::HostContract>,
    declaration_types: Option<&'a crate::semantic::DeclarationTypeResolver>,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct ModuleAnalysisContext<'a> {
    pub host_contract: Option<&'a rils_host::HostContract>,
    pub declaration_types: Option<&'a crate::semantic::DeclarationTypeResolver>,
}

impl Analyzer {
    fn new(input: AnalyzerInput<'_>) -> Self {
        let AnalyzerInput {
            source_id,
            host_functions,
            host_types,
            program,
            external_exports,
            module_path,
            host_type_resolutions,
            host_contract,
            declaration_types,
        } = input;
        let mut declaration_types = declaration_types.cloned().unwrap_or_else(|| {
            crate::semantic::DeclarationTypeResolver::from_programs([(module_path, program)])
        });
        declaration_types.extend_exports(external_exports);
        for name in host_types {
            if !declaration_types.is_declared_type(name) {
                declaration_types.extend_host_type(name, true);
            }
        }
        if let Some(host) = host_contract {
            declaration_types.extend_host_contract(host);
        }
        let definition_modules = external_exports
            .values()
            .flatten()
            .filter_map(|export| {
                let span = export.span.filter(|span| span.source == source_id)?;
                Some((span, export.module_path.clone()))
            })
            .collect();
        let mut module_exports = collect_module_exports(
            &program.statements,
            module_path,
            &declaration_types.packages,
        );
        for (module, exports) in external_exports {
            module_exports.entry(module.clone()).or_insert_with(|| {
                exports
                    .iter()
                    .map(|export| ModuleExport {
                        canonical_path: export.canonical_path.clone(),
                        visibility: export.visibility.clone(),
                        declaration_visibility: export.declaration_visibility.clone(),
                        name: export.name.clone(),
                        target_module: export.target_module.clone(),
                        span: export.span,
                        external_function: export.external_function.clone(),
                        definition_id: export.definition_id,
                        kind: export.kind,
                        inferred_type: export.inferred_type.clone(),
                        detail: export.detail.clone(),
                        module_path: export.module_path.clone(),
                        fields: export.fields.clone(),
                    })
                    .collect()
            });
        }
        crate::exports::extend_external_declarations(
            &mut module_exports,
            host_functions,
            host_types,
        );
        crate::exports::mark_language_functions(&mut module_exports, program);
        let export_diagnostics = crate::exports::resolve_package_reexports(
            &mut module_exports,
            [(module_path, program)],
            &declaration_types.packages,
        );
        declaration_types.extend_exports(&module_exports);
        let mut globals = HashMap::new();
        let mut struct_fields = HashMap::new();
        let mut indexed_external_fields = HashSet::new();
        for exports in external_exports.values() {
            for export in exports {
                if export.fields.is_empty()
                    || export.span.is_some_and(|span| span.source == source_id)
                    || !indexed_external_fields.insert((export.canonical_path.clone(), export.span))
                {
                    continue;
                }
                struct_fields
                    .entry(export.canonical_path.clone())
                    .or_insert_with(Vec::new)
                    .push(
                        export
                            .fields
                            .iter()
                            .map(|field| {
                                (
                                    field.name.clone(),
                                    StructFieldSymbol {
                                        visibility: field.visibility.clone(),
                                        span: field.span,
                                        ty: field.ty.clone(),
                                        owner: export.name.clone(),
                                    },
                                )
                            })
                            .collect(),
                    );
            }
        }
        for name in rils_builtins::STANDARD_NATIVE_MACROS
            .iter()
            .filter(|definition| !definition.target.is_empty())
            .map(|definition| definition.target)
        {
            globals.insert(
                name.into(),
                Definition {
                    canonical_path: None,
                    external_function: None,
                    span: None,
                    id: None,
                    kind: SymbolKind::Function,
                    container: None,
                },
            );
        }
        for name in rils_builtins::builtin_module_members("prelude") {
            if let Some((owner, _)) = rils_builtins::builtin_variant(name) {
                globals.insert(
                    (*name).into(),
                    Definition {
                        canonical_path: None,
                        external_function: None,
                        span: None,
                        id: None,
                        kind: SymbolKind::Variant,
                        container: Some(SymbolContainer::Type(owner.path.into())),
                    },
                );
            }
        }
        if !module_path.is_empty()
            && let Some(exports) = external_exports.get("")
        {
            for export in exports {
                if export.target_module.is_some()
                    && export.span.is_none_or(|span| span.start == span.end)
                {
                    continue;
                }
                globals.entry(export.name.clone()).or_insert(Definition {
                    canonical_path: Some(export.canonical_path.clone()),
                    external_function: export.external_function.clone(),
                    span: export.span,
                    id: export.definition_id,
                    kind: export.kind,
                    container: Some(SymbolContainer::Module("crate".into())),
                });
            }
        }
        for builtin in rils_builtins::BUILTINS {
            if builtin.path.contains("::") || builtin.structural_sequence.is_some() {
                continue;
            }
            let kind = match builtin.kind {
                rils_builtins::BuiltinKind::Module => SymbolKind::Module,
                rils_builtins::BuiltinKind::Trait => SymbolKind::Trait,
                rils_builtins::BuiltinKind::Primitive
                | rils_builtins::BuiltinKind::Struct
                | rils_builtins::BuiltinKind::Enum => SymbolKind::Type,
                rils_builtins::BuiltinKind::Function => SymbolKind::Function,
                rils_builtins::BuiltinKind::Macro => SymbolKind::Macro,
            };
            globals.insert(
                builtin.path.into(),
                Definition {
                    canonical_path: Some(builtin.path.into()),
                    external_function: None,
                    span: None,
                    id: None,
                    kind,
                    container: None,
                },
            );
        }
        for name in ["core", "std", "prelude", "crate", "self", "super"] {
            globals.insert(
                name.into(),
                Definition {
                    canonical_path: None,
                    external_function: None,
                    span: None,
                    id: None,
                    kind: SymbolKind::Module,
                    container: None,
                },
            );
        }
        let prelude = globals;
        let mut globals = HashMap::new();
        for name in host_functions.keys() {
            let Some(root) = name.split("::").next() else {
                continue;
            };
            globals.entry(root.into()).or_insert(Definition {
                canonical_path: None,
                external_function: None,
                span: None,
                id: None,
                kind: if name.contains("::") {
                    SymbolKind::Module
                } else {
                    SymbolKind::Function
                },
                container: None,
            });
        }
        for name in host_types {
            let Some(root) = name.split("::").next() else {
                continue;
            };
            globals.entry(root.into()).or_insert(Definition {
                canonical_path: None,
                external_function: None,
                span: None,
                id: None,
                kind: if name.contains("::") {
                    SymbolKind::Module
                } else {
                    SymbolKind::Type
                },
                container: None,
            });
        }
        let host_signature_types = host_functions
            .values()
            .flat_map(|signature| {
                signature
                    .parameters
                    .iter()
                    .flatten()
                    .chain(std::iter::once(&signature.return_type))
            })
            .filter_map(|ty| match ty {
                Type::Named { name, arguments } if arguments.is_empty() => Some(name.as_str()),
                _ => None,
            })
            .map(str::to_owned)
            .collect();
        let mut analyzer = Self {
            source_id,
            next_symbol: HashMap::new(),
            scopes: vec![prelude, globals],
            module_scope_start: 0,
            module_path: module_path.to_vec(),
            definition_modules,
            module_exports,
            inherent_methods: HashMap::new(),
            enum_variants: HashMap::new(),
            struct_fields,
            member_receivers: HashMap::new(),
            expression_ids: crate::semantic::ExpressionIdentityMap::allocate(program, source_id),
            pattern_ids: crate::semantic::PatternIdentityMap::allocate(program, source_id),
            host_type_resolutions: host_type_resolutions.clone(),
            host_contract: host_contract.cloned(),
            self_types: vec![None],
            derived_origins: declaration_types.derived_source_origins(),
            inside_derive: false,
            self_type_references: collect_self_type_references(program),
            type_aliases: HashMap::new(),
            declaration_types,
            host_functions: host_functions.clone(),
            host_types: host_types.clone(),
            host_signature_types,
            result: DocumentAnalysis {
                diagnostics: export_diagnostics,
                ..DocumentAnalysis::default()
            },
            owner_ids: crate::semantic::SemanticOwnerIds::default(),
        };
        analyzer.collect_host_enum_variants();
        analyzer
    }

    fn analyze(
        mut self,
        program: &Program,
        inference_program: &Program,
        host_type_resolutions: &crate::HostTypeResolutionResults,
    ) -> DocumentAnalysis {
        #[cfg(test)]
        ANALYZED_SOURCES.with_borrow_mut(|sources| sources.push(self.source_id));
        self.collect_inherent_methods(&program.statements);
        self.collect_enum_variants(&program.statements);
        self.collect_struct_fields(&program.statements);
        self.collect_type_aliases(&program.statements, &mut self.module_path.clone());
        self.result.layout_diagnostics =
            crate::recursive_types::analyze(program, &self.declaration_types, &self.module_path);
        self.result
            .diagnostics
            .extend(self.result.layout_diagnostics.iter().cloned());
        self.macros(program);
        self.module_statements(&program.statements);
        let root_sources = program
            .statements
            .iter()
            .map(|statement| statement.span().source)
            .chain([self.source_id])
            .collect::<HashSet<_>>();
        for source in root_sources {
            self.record_root_scopes(Span::in_source(source, 0, usize::MAX));
        }
        self.type_references(program);
        let mut inference_functions = self.host_functions.clone();
        self.result.source_revisions = self.declaration_types.identities.revisions().clone();
        let mut declaration_types = self.declaration_types.clone();
        for (module, exports) in &self.module_exports {
            for export in exports {
                let Some(Type::Function {
                    parameters,
                    return_type,
                }) = &export.inferred_type
                else {
                    continue;
                };
                let signature = if let Some(span) = export.span
                    && let Some(Type::Function {
                        parameters,
                        return_type,
                    }) = declaration_types
                        .function_by_definition(span)
                        .map(|declaration| declaration.signature)
                {
                    FunctionSignature {
                        parameters,
                        return_type: *return_type,
                    }
                } else {
                    let declaration_module = export
                        .module_path
                        .split("::")
                        .filter(|segment| !segment.is_empty())
                        .map(str::to_owned)
                        .collect::<Vec<_>>();
                    FunctionSignature {
                        parameters: parameters.as_ref().map(|types| {
                            types
                                .iter()
                                .map(|ty| declaration_types.resolve(ty, &declaration_module))
                                .collect()
                        }),
                        return_type: declaration_types.resolve(return_type, &declaration_module),
                    }
                };
                let paths = if module.is_empty() {
                    vec![export.name.clone(), format!("crate::{}", export.name)]
                } else {
                    vec![
                        format!("{module}::{}", export.name),
                        format!("crate::{module}::{}", export.name),
                    ]
                };
                for path in paths {
                    inference_functions
                        .entry(path)
                        .or_insert_with(|| signature.clone());
                }
            }
        }
        let inference = type_inference::infer_with_host_functions_and_host_types(
            inference_program,
            self.source_id,
            &inference_functions,
            host_type_resolutions,
            self.host_contract.as_ref(),
            (&mut declaration_types, &self.module_path),
            &self.result,
        );
        self.result
            .typeck_results
            .resolved_patterns
            .extend(inference.resolved_patterns);
        self.result
            .typeck_results
            .implicit_reborrows
            .extend(inference.implicit_reborrows);
        self.result
            .diagnostics
            .extend(inference.pattern_diagnostics.iter().cloned());
        self.result.pattern_diagnostics = inference.pattern_diagnostics;
        let stdlib_generated_sources: HashSet<SourceId> = program
            .generated_sources
            .iter()
            .filter(|source| {
                source.name.starts_with("<stdlib-impl:") || source.name.starts_with("<stdlib:")
            })
            .map(|source| source.id)
            .collect();
        self.result.bound_trait_members.extend(
            inference
                .bound_receivers
                .iter()
                .filter(|(id, _)| {
                    stdlib_generated_sources.is_empty()
                        || !stdlib_generated_sources.contains(&id.source)
                })
                .map(|(id, receiver)| (*id, declaration_types.bound_methods(receiver))),
        );
        let completion_types = inference
            .expression_types_by_id
            .iter()
            .filter(|(id, _)| {
                stdlib_generated_sources.is_empty()
                    || !stdlib_generated_sources.contains(&id.source)
            })
            .map(|(_, ty)| ty);
        self.result
            .collect_member_completions(&declaration_types, completion_types);
        // Every checker consumes the same immutable source AST. Canonical Host
        // identities live in side tables and must not be written back into syntax.
        let checker_expression_ids =
            crate::semantic::ExpressionIdentityMap::allocate(program, self.source_id);
        let checker_pattern_ids =
            crate::semantic::PatternIdentityMap::allocate(program, self.source_id);
        self.enrich_member_symbols(&inference.expression_types_by_id);
        let expression_types = crate::semantic::ExpressionTypes::new(
            &checker_expression_ids,
            &checker_pattern_ids,
            &inference.expression_types_by_id,
            &self.result.typeck_results,
        );
        let control_flow = crate::control_flow::analyze(
            program,
            expression_types,
            self.host_contract.as_ref(),
            &self.module_path,
            &declaration_types,
        );
        self.result.checked_type_diagnostics.extend(
            control_flow
                .iter()
                .filter(|error| error.severity == DiagnosticSeverity::Error)
                .cloned(),
        );
        self.result.diagnostics.extend(control_flow);
        let ownership = crate::ownership::analyze(
            program,
            &inference.binding_types,
            expression_types,
            (&declaration_types, &self.module_path),
        );
        self.result
            .ownership_diagnostics
            .extend(ownership.diagnostics.iter().cloned());
        self.result.diagnostics.extend(ownership.diagnostics);
        self.result
            .generic_ownership_diagnostics
            .extend(ownership.generic_diagnostics);
        let early_drops = ownership.early_drops;
        let deferred_projections = ownership.deferred_projections;
        self.result.diagnostics.extend(crate::copy_types::validate(
            program,
            &self.module_path,
            &declaration_types,
        ));
        let derive_diagnostics =
            derive_fields::analyze(program, &self.module_path, &declaration_types);
        let failed_derive_origins: HashSet<Span> = self
            .derived_origins
            .iter()
            .copied()
            .filter(|origin| {
                derive_diagnostics.iter().any(|error| {
                    error.span.source == origin.source
                        && error.span.start >= origin.start
                        && error.span.end <= origin.end
                })
            })
            .collect();
        let static_types = crate::static_type_check::analyze(
            program,
            expression_types,
            self.source_id,
            host_type_resolutions,
            (&declaration_types, &self.module_path),
            &self.result.symbols,
        );
        let keep_static =
            |error: &&AnalysisDiagnostic| !failed_derive_origins.contains(&error.span);
        self.result
            .generic_type_diagnostics
            .extend(derive_diagnostics.iter().cloned());
        self.result.diagnostics.extend(derive_diagnostics);
        self.result
            .diagnostics
            .extend(static_types.diagnostics.iter().filter(keep_static).cloned());
        self.result
            .visibility_diagnostics
            .extend(static_types.visibility_diagnostics);
        self.result.generic_type_diagnostics.extend(
            static_types
                .generic_type_diagnostics
                .iter()
                .filter(keep_static)
                .cloned(),
        );
        let trait_check = crate::trait_check::analyze_with_declarations(
            program,
            &self.host_types,
            &declaration_types,
            &self.module_path,
        );
        self.result
            .impl_coherence_diagnostics
            .extend(trait_check.coherence_diagnostics);
        self.result.diagnostics.extend(trait_check.diagnostics);
        self.result
            .verified_trait_impl_spans
            .extend(trait_check.verified_impls);
        self.result.diagnostics.extend(
            crate::format_check::analyze(
                program,
                expression_types,
                &self.host_types,
                &declaration_types,
                &self.module_path,
            )
            .into_iter()
            .filter(|error| !failed_derive_origins.contains(&error.span)),
        );
        self.result.typeck_results.early_drops.extend(early_drops);
        for (initializer, diagnostic) in inference.inference_diagnostics {
            let cause = self.result.diagnostics.iter().find(|error| {
                error.severity == DiagnosticSeverity::Error
                    && error.span.source == initializer.source
                    && error.span.start >= initializer.start
                    && error.span.end <= initializer.end
            });
            if let Some(cause) = cause {
                self.result.checked_type_diagnostics.push(cause.clone());
            } else {
                self.result.diagnostics.push(diagnostic.clone());
                self.result.checked_type_diagnostics.push(diagnostic);
            }
        }
        self.result.sort_diagnostics();
        let definition_ids = SymbolOccurrence::source_last(&self.result.symbols)
            .filter_map(|symbol| {
                symbol
                    .is_definition
                    .then_some((symbol.span, symbol.symbol_id?))
            })
            .collect::<HashMap<_, _>>();
        for symbol in &mut self.result.symbols {
            let mut from_inference = false;
            if symbol.is_definition {
                if let Some(inferred_type) = inference.binding_types.get(&symbol.span) {
                    symbol.inferred_type = Some(inferred_type.clone());
                    from_inference = true;
                }
            }
            if let Some(definition_span) = symbol.definition_span {
                if symbol.definition_id.is_none() {
                    symbol.definition_id = definition_ids.get(&definition_span).copied();
                }
                if let Some(inferred_type) = inference.binding_types.get(&definition_span) {
                    symbol.inferred_type = Some(inferred_type.clone());
                    from_inference = true;
                }
            }
            if let Some(ty) = &symbol.inferred_type
                && !(symbol.kind == SymbolKind::Trait && symbol.definition_span.is_none())
            {
                if from_inference {
                    symbol.inferred_type = Some(declaration_types.resolve_canonical(ty));
                } else {
                    let module = match &symbol.container {
                        Some(SymbolContainer::Module(module)) => module
                            .split("::")
                            .filter(|segment| !segment.is_empty() && *segment != "crate")
                            .map(str::to_owned)
                            .collect(),
                        _ => self.module_path.clone(),
                    };
                    symbol.inferred_type = Some(declaration_types.resolve(ty, &module));
                }
            }
        }
        let definition_details = self
            .result
            .symbols
            .iter()
            .filter_map(|symbol| {
                symbol
                    .is_definition
                    .then_some((symbol.symbol_id?, symbol.detail.clone()?))
            })
            .collect::<HashMap<_, _>>();
        for symbol in &mut self.result.symbols {
            if !symbol.is_definition && symbol.detail.is_none() {
                symbol.detail = symbol
                    .definition_id
                    .and_then(|id| definition_details.get(&id).cloned());
            }
        }
        // Host declarations injected by an embedding compiler have empty
        // synthetic spans. They participate in name and type resolution but
        // must never become editor symbols for the user's source document.
        self.result
            .symbols
            .retain(|symbol| symbol.span.start < symbol.span.end);
        self.result.inlay_hints = inference
            .hints
            .into_iter()
            .map(|hint| InlayTypeHint::from_inference(hint, &declaration_types))
            .collect();
        let def_map = crate::semantic::DefMap::from_symbols_and_owners(
            &self.result.symbols,
            std::mem::take(&mut self.owner_ids),
        );
        for pending in deferred_projections {
            let definition = match &pending.owner {
                crate::ownership::PendingOwner::Function(span) => def_map.resolution(*span),
                crate::ownership::PendingOwner::Method {
                    source_method,
                    name_span,
                } => def_map
                    .method_resolution(source_method)
                    .or_else(|| def_map.resolution(*name_span)),
            };
            let Some(body) = definition.and_then(|definition| def_map.body(definition)) else {
                self.result.diagnostics.push(AnalysisDiagnostic::error(
                    "generic projection has no source function identity",
                    pending.owner.span(),
                ));
                continue;
            };
            self.result
                .generic_shared_projections
                .entry(body)
                .or_default()
                .push(pending.constraint);
        }
        self.result.verified_trait_impls =
            std::mem::take(&mut self.result.verified_trait_impl_spans)
                .into_iter()
                .filter_map(|span| def_map.impl_at(span))
                .collect();
        let typeck_results = &mut self.result.typeck_results;
        typeck_results.set_expression_types(
            inference.expression_ids.into_ids(),
            inference.expression_types_by_id,
        );
        for (id, name) in inference.sum_constructors {
            typeck_results.resolve_call(id, crate::semantic::ResolvedCall::SumConstructor { name });
        }
        let pattern_errors = crate::semantic::resolve_program_calls(
            program,
            self.source_id,
            &def_map,
            &self.host_functions,
            typeck_results,
            (&declaration_types, &self.module_path),
            (host_type_resolutions, self.host_contract.as_ref()),
        );
        self.result
            .diagnostics
            .extend(pattern_errors.iter().cloned());
        self.result.pattern_diagnostics.extend(pattern_errors);
        self.result.def_map = def_map;
        crate::callable_analysis::refresh(
            &[(self.source_id, &self.module_path, program)],
            &declaration_types,
            &mut self.result,
        );
        self.result
    }
}

#[cfg(test)]
#[path = "../tests/unit/analysis.rs"]
mod tests;
