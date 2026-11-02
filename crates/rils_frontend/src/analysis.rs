mod associated;
mod collector;
mod default_scope;
mod derive_fields;
mod details;
mod scope;
mod symbols;
mod types;
mod visitor;
pub use scope::VisibleName;

use details::*;

use std::collections::{HashMap, HashSet};

use crate::{
    FrontendError,
    ast::{
        AssociatedType, Block, EnumVariant, Expr, GenericParameter, ImplMethod, NamedField,
        Parameter, Pattern, Program, RecordField, Stmt, TraitMethod,
    },
    source::{SourceId, Span, SymbolId},
    type_inference,
    types::{FunctionSignature, Type},
};

#[path = "analysis/imports.rs"]
mod imports;

pub use crate::semantic::{SymbolContainer, SymbolKind};
use imports::{ModuleExport, collect_module_exports};

/// A public declaration exported by a module outside the document currently
/// being analyzed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalModuleExport {
    /// Canonical module path for module aliases; absent for other declarations.
    pub target_module: Option<String>,
    pub name: String,
    pub span: Span,
    pub definition_id: Option<SymbolId>,
    pub kind: SymbolKind,
    pub inferred_type: Option<Type>,
    pub detail: Option<String>,
    pub module_path: String,
    pub fields: Vec<ExternalTypeField>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalTypeField {
    pub name: String,
    pub span: Span,
    pub ty: Type,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SymbolOccurrence {
    pub name: String,
    pub span: Span,
    pub definition_span: Option<Span>,
    pub symbol_id: Option<SymbolId>,
    pub definition_id: Option<SymbolId>,
    pub kind: SymbolKind,
    pub is_definition: bool,
    pub inferred_type: Option<Type>,
    pub detail: Option<String>,
    pub container: Option<SymbolContainer>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnalysisDiagnostic {
    pub message: String,
    pub span: Span,
    pub severity: DiagnosticSeverity,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiagnosticSeverity {
    Error,
    Warning,
}

impl AnalysisDiagnostic {
    /// Creates an error diagnostic that can be attached to a best-effort
    /// analysis result by editor tooling.
    pub fn error(message: impl Into<String>, span: Span) -> Self {
        Self {
            message: message.into(),
            span,
            severity: DiagnosticSeverity::Error,
        }
    }

    pub(crate) fn warning(message: impl Into<String>, span: Span) -> Self {
        Self {
            message: message.into(),
            span,
            severity: DiagnosticSeverity::Warning,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DocumentAnalysis {
    lexical_scopes: Vec<scope::LexicalScope>,
    associated_owners: HashMap<Span, Type>,
    native_trait_members: HashMap<Type, Vec<(String, String)>>,
    pub diagnostics: Vec<AnalysisDiagnostic>,
    /// Generic bodies must be valid for their declared bounds, independently of
    /// the concrete arguments a dynamic interpreter happens to receive.
    pub generic_ownership_diagnostics: Vec<AnalysisDiagnostic>,
    pub generic_type_diagnostics: Vec<AnalysisDiagnostic>,
    /// Source-owned projections requiring a concrete generic instantiation.
    pub generic_shared_projections: HashMap<crate::BodyId, Vec<crate::SharedProjectionConstraint>>,
    pub symbols: Vec<SymbolOccurrence>,
    pub inlay_hints: Vec<InlayTypeHint>,
    pub def_map: crate::semantic::DefMap,
    pub typeck_results: crate::semantic::TypeckResults,
    pub host_type_resolutions: crate::HostTypeResolutionResults,
    pub verified_trait_impls: Vec<crate::ImplId>,
    verified_trait_impl_spans: Vec<Span>,
}

impl DocumentAnalysis {
    /// Applicable native trait methods for a resolved receiver type.
    pub fn native_trait_members(&self, receiver: &Type) -> &[(String, String)] {
        let receiver = match receiver {
            Type::Reference { inner, .. } => inner.as_ref(),
            receiver => receiver,
        };
        self.native_trait_members
            .get(receiver)
            .map_or(&[], Vec::as_slice)
    }
    /// Returns the first blocking diagnostic in source order.
    pub fn first_error(&self) -> Option<&AnalysisDiagnostic> {
        self.diagnostics
            .iter()
            .find(|diagnostic| diagnostic.severity == DiagnosticSeverity::Error)
    }

    pub(crate) fn extend(&mut self, other: Self) {
        self.associated_owners.extend(other.associated_owners);
        self.native_trait_members.extend(other.native_trait_members);
        self.lexical_scopes.extend(other.lexical_scopes);
        self.diagnostics.extend(other.diagnostics);
        self.generic_ownership_diagnostics
            .extend(other.generic_ownership_diagnostics);
        self.generic_type_diagnostics
            .extend(other.generic_type_diagnostics);
        for (body, projections) in other.generic_shared_projections {
            self.generic_shared_projections
                .entry(body)
                .or_default()
                .extend(projections);
        }
        self.symbols.extend(other.symbols);
        self.inlay_hints.extend(other.inlay_hints);
        self.def_map.extend(other.def_map);
        self.typeck_results.extend(other.typeck_results);
        self.host_type_resolutions
            .extend(other.host_type_resolutions);
        self.verified_trait_impls.extend(other.verified_trait_impls);
        self.verified_trait_impl_spans
            .extend(other.verified_trait_impl_spans);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlayTypeHint {
    pub position: usize,
    pub span: Span,
    pub label: String,
}

#[derive(Clone)]
struct Definition {
    span: Option<Span>,
    id: Option<SymbolId>,
    kind: SymbolKind,
    container: Option<SymbolContainer>,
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
    span: Span,
    ty: Type,
    detail: String,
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
        host_contract: None,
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
    analysis
        .diagnostics
        .sort_by_key(|diagnostic| (diagnostic.span.start, diagnostic.span.end));
    analysis
        .diagnostics
        .dedup_by(|left, right| left.span == right.span && left.message == right.message);
}

struct Analyzer {
    language_declaration_spans: Vec<Span>,
    builtin_globals: HashMap<String, SymbolKind>,
    source_id: SourceId,
    next_symbol: HashMap<SourceId, u32>,
    scopes: Vec<HashMap<String, Definition>>,
    glob_imports: Vec<bool>,
    module_path: Vec<String>,
    definition_modules: HashMap<Span, String>,
    module_exports: HashMap<String, Vec<ModuleExport>>,
    trait_members: HashMap<(String, String), Span>,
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
    self_type_references: HashMap<Span, String>,
    type_aliases: HashMap<Span, String>,
    host_functions: HashMap<String, FunctionSignature>,
    host_types: HashSet<String>,
    host_type_segments: HashSet<String>,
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
            .filter(|export| export.span.source == source_id)
            .map(|export| (export.span, export.module_path.clone()))
            .collect();
        let mut module_exports = collect_module_exports(&program.statements, module_path);
        for (module, exports) in external_exports {
            module_exports.entry(module.clone()).or_insert_with(|| {
                exports
                    .iter()
                    .map(|export| ModuleExport {
                        name: export.name.clone(),
                        target_module: export.target_module.clone(),
                        span: export.span,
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
        let export_diagnostics =
            crate::exports::resolve_reexports(&mut module_exports, [(module_path, program)]);
        let mut globals = HashMap::new();
        let mut struct_fields = HashMap::new();
        let mut indexed_external_fields = HashSet::new();
        for exports in external_exports.values() {
            for export in exports {
                if export.fields.is_empty()
                    || export.span.source == source_id
                    || !indexed_external_fields.insert((export.name.clone(), export.span))
                {
                    continue;
                }
                struct_fields
                    .entry(crate::exports::join_path(&export.module_path, &export.name))
                    .or_insert_with(Vec::new)
                    .push(
                        export
                            .fields
                            .iter()
                            .map(|field| {
                                (
                                    field.name.clone(),
                                    StructFieldSymbol {
                                        span: field.span,
                                        ty: field.ty.clone(),
                                        detail: format!("field {}: {}", field.name, field.ty),
                                        owner: export.name.clone(),
                                    },
                                )
                            })
                            .collect(),
                    );
            }
        }
        for name in [
            "#rils_native_print",
            "#rils_native_println",
            "#rils_native_assert",
            "None",
        ] {
            globals.insert(
                name.into(),
                Definition {
                    span: None,
                    id: None,
                    kind: SymbolKind::Function,
                    container: None,
                },
            );
        }
        if !module_path.is_empty()
            && let Some(exports) = external_exports.get("")
        {
            for export in exports {
                if export.target_module.is_some() && export.span.start == export.span.end {
                    continue;
                }
                globals.entry(export.name.clone()).or_insert(Definition {
                    span: Some(export.span),
                    id: export.definition_id,
                    kind: export.kind,
                    container: Some(SymbolContainer::Module("crate".into())),
                });
            }
        }
        for builtin in rils_builtins::BUILTINS {
            if builtin.path.contains("::") {
                continue;
            }
            let kind = match builtin.kind {
                rils_builtins::BuiltinKind::Module => SymbolKind::Module,
                rils_builtins::BuiltinKind::Trait => SymbolKind::Trait,
                rils_builtins::BuiltinKind::Primitive
                | rils_builtins::BuiltinKind::Struct
                | rils_builtins::BuiltinKind::Enum => SymbolKind::Type,
                rils_builtins::BuiltinKind::Function => SymbolKind::Function,
            };
            globals.insert(
                builtin.path.into(),
                Definition {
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
                    span: None,
                    id: None,
                    kind: SymbolKind::Module,
                    container: None,
                },
            );
        }
        let builtin_globals = globals
            .iter()
            .filter(|(_, definition)| definition.span.is_none())
            .map(|(name, definition)| (name.clone(), definition.kind))
            .collect();
        for name in host_functions.keys() {
            let Some(root) = name.split("::").next() else {
                continue;
            };
            globals.entry(root.into()).or_insert(Definition {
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
        let host_type_segments = host_functions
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
            .flat_map(|name| name.split("::").map(str::to_owned))
            .chain(
                host_types
                    .iter()
                    .flat_map(|name| name.split("::").map(str::to_owned)),
            )
            .collect();
        let mut analyzer = Self {
            language_declaration_spans: program.language_declaration_spans.clone(),
            builtin_globals,
            source_id,
            next_symbol: HashMap::new(),
            scopes: vec![globals],
            glob_imports: vec![false],
            module_path: module_path.to_vec(),
            definition_modules,
            module_exports,
            trait_members: HashMap::new(),
            inherent_methods: HashMap::new(),
            enum_variants: HashMap::new(),
            struct_fields,
            member_receivers: HashMap::new(),
            expression_ids: crate::semantic::ExpressionIdentityMap::allocate(program, source_id),
            pattern_ids: crate::semantic::PatternIdentityMap::allocate(program, source_id),
            host_type_resolutions: host_type_resolutions.clone(),
            host_contract: host_contract.cloned(),
            self_types: vec![None],
            self_type_references: collect_self_type_references(program),
            type_aliases: HashMap::new(),
            declaration_types,
            host_functions: host_functions.clone(),
            host_types: host_types.clone(),
            host_type_segments,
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
        self.collect_trait_members(&program.statements);
        self.collect_inherent_methods(&program.statements);
        self.collect_enum_variants(&program.statements);
        self.collect_struct_fields(&program.statements);
        self.collect_type_aliases(&program.statements, &mut self.module_path.clone());
        self.result
            .diagnostics
            .extend(crate::recursive_types::analyze(
                program,
                &self.declaration_types,
                &self.module_path,
            ));
        self.macros(program);
        self.statements(&program.statements);
        let root_sources = program
            .statements
            .iter()
            .map(|statement| statement.span().source)
            .chain([self.source_id])
            .collect::<HashSet<_>>();
        for source in root_sources {
            self.record_scope(Span::in_source(source, 0, usize::MAX));
        }
        self.type_references(program);
        let mut inference_functions = self.host_functions.clone();
        let declaration_types = self.declaration_types.clone();
        for (module, exports) in &self.module_exports {
            for export in exports {
                let Some(Type::Function {
                    parameters,
                    return_type,
                }) = &export.inferred_type
                else {
                    continue;
                };
                let declaration_module = export
                    .module_path
                    .split("::")
                    .filter(|segment| !segment.is_empty())
                    .map(str::to_owned)
                    .collect::<Vec<_>>();
                let signature = FunctionSignature {
                    parameters: parameters.as_ref().map(|types| {
                        types
                            .iter()
                            .map(|ty| declaration_types.resolve(ty, &declaration_module))
                            .collect()
                    }),
                    return_type: declaration_types.resolve(return_type, &declaration_module),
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
            (&declaration_types, &self.module_path),
        );
        for ty in inference.expression_types_by_id.values() {
            let ty = match ty {
                Type::Reference { inner, .. } => inner.as_ref(),
                ty => ty,
            };
            if self.result.native_trait_members.contains_key(ty) {
                continue;
            }
            let mut members = Vec::new();
            if matches!(ty, Type::Named { name, .. } if declaration_types.is_declared_type(name)) {
                self.result.native_trait_members.insert(ty.clone(), members);
                continue;
            }
            if !ty.is_concrete_type() {
                self.result.native_trait_members.insert(ty.clone(), members);
                continue;
            }
            for declaration in rils_builtins::BUILTINS
                .iter()
                .filter(|declaration| declaration.kind == rils_builtins::BuiltinKind::Trait)
            {
                for member in declaration
                    .members
                    .iter()
                    .filter(|member| member.receiver.is_some() && member.native_symbol.is_some())
                {
                    let candidates = crate::standard_library::native_trait_method_candidates(
                        member.name,
                        |owner| declaration_types.implements_trait(ty, owner),
                    );
                    if let [(owner, _)] = candidates.as_slice()
                        && declaration_types
                            .member_candidates(ty, member.name)
                            .is_none_or(|available| {
                                available
                                    .iter()
                                    .filter(|(_, result)| {
                                        *result == crate::semantic::TraitObligation::Satisfied
                                    })
                                    .count()
                                    == 1
                            })
                    {
                        members.push((owner.clone(), member.name.to_owned()));
                    }
                }
            }
            members.sort();
            members.dedup();
            self.result.native_trait_members.insert(ty.clone(), members);
        }
        // Every checker consumes the same immutable source AST. Canonical Host
        // identities live in side tables and must not be written back into syntax.
        let checker_expression_ids =
            crate::semantic::ExpressionIdentityMap::allocate(program, self.source_id);
        let expression_types = crate::semantic::ExpressionTypes::new(
            &checker_expression_ids,
            &inference.expression_types_by_id,
        );
        self.enrich_member_symbols(&inference.expression_types_by_id);
        self.result.diagnostics.extend(crate::control_flow::analyze(
            program,
            expression_types,
            self.host_contract.as_ref(),
            &self.module_path,
        ));
        let ownership = crate::ownership::analyze(
            program,
            &inference.binding_types,
            expression_types,
            (&declaration_types, &self.module_path),
        );
        self.result.diagnostics.extend(ownership.diagnostics);
        self.result
            .generic_ownership_diagnostics
            .extend(ownership.generic_diagnostics);
        let deferred_projections = ownership.deferred_projections;
        self.result.diagnostics.extend(crate::copy_types::validate(
            program,
            &self.module_path,
            &declaration_types,
        ));
        let static_types = crate::static_type_check::analyze(
            program,
            expression_types,
            self.source_id,
            host_type_resolutions,
            (&declaration_types, &self.module_path),
            &self.result.symbols,
        );
        self.result.diagnostics.extend(static_types.diagnostics);
        self.result
            .generic_type_diagnostics
            .extend(static_types.generic_type_diagnostics);
        let trait_check = crate::trait_check::analyze_with_declarations(
            program,
            &self.host_types,
            &declaration_types,
            &self.module_path,
        );
        let derive_diagnostics =
            derive_fields::analyze(program, &self.module_path, &declaration_types);
        self.result
            .generic_type_diagnostics
            .extend(derive_diagnostics.iter().cloned());
        self.result.diagnostics.extend(derive_diagnostics);
        self.result.diagnostics.extend(trait_check.diagnostics);
        self.result
            .verified_trait_impl_spans
            .extend(trait_check.verified_impls);
        self.result.diagnostics.extend(crate::format_check::analyze(
            program,
            expression_types,
            &self.host_types,
            &declaration_types,
            &self.module_path,
        ));
        self.result
            .diagnostics
            .sort_by_key(|diagnostic| (diagnostic.span.start, diagnostic.span.end));
        self.result
            .diagnostics
            .dedup_by(|left, right| left.span == right.span && left.message == right.message);
        let definition_ids = self
            .result
            .symbols
            .iter()
            .filter_map(|symbol| {
                symbol
                    .is_definition
                    .then_some((symbol.span, symbol.symbol_id?))
            })
            .collect::<HashMap<_, _>>();
        for symbol in &mut self.result.symbols {
            if symbol.is_definition {
                if let Some(inferred_type) = inference.binding_types.get(&symbol.span) {
                    symbol.inferred_type = Some(inferred_type.clone());
                }
            }
            if let Some(definition_span) = symbol.definition_span {
                if symbol.definition_id.is_none() {
                    symbol.definition_id = definition_ids.get(&definition_span).copied();
                }
                if let Some(inferred_type) = inference.binding_types.get(&definition_span) {
                    symbol.inferred_type = Some(inferred_type.clone());
                }
            }
            if let Some(ty) = &symbol.inferred_type {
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
            .map(|hint| InlayTypeHint {
                position: hint.position,
                span: hint.span,
                label: format!("{}{}", hint.prefix, declaration_types.display(&hint.ty)),
            })
            .collect();
        let def_map = crate::semantic::DefMap::from_symbols_and_owners(
            &self.result.symbols,
            std::mem::take(&mut self.owner_ids),
        );
        for pending in deferred_projections {
            let Some(body) = def_map
                .resolution(pending.owner_name)
                .and_then(|definition| def_map.body(definition))
            else {
                self.result.diagnostics.push(AnalysisDiagnostic::error(
                    "generic projection has no source function identity",
                    pending.owner_name,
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
        let mut typeck_results = crate::semantic::TypeckResults::from_expression_types(
            inference.expression_ids.into_ids(),
            inference.expression_types_by_id,
        );
        for (id, name) in inference.sum_constructors {
            typeck_results.resolve_call(id, crate::semantic::ResolvedCall::SumConstructor { name });
        }
        crate::semantic::resolve_program_calls(
            program,
            self.source_id,
            &def_map,
            &self.host_functions,
            &mut typeck_results,
            (&declaration_types, &self.module_path),
            host_type_resolutions,
        );
        self.result.def_map = def_map;
        self.result.typeck_results = typeck_results;
        self.result
    }
}

#[cfg(test)]
#[path = "../tests/unit/analysis.rs"]
mod tests;
