pub mod analysis;
mod builtin_impls;
mod callable_analysis;
pub use builtin_impls::{
    BuiltinImpl, append_bytecode_builtin_impls, append_reachable_bytecode_builtin_impls,
    builtin_impl_function_name, builtin_impl_method_with, builtin_impl_trait, builtin_impls,
    specialize_builtin_impl,
};
pub mod constant_data;
mod control_flow;
pub mod copy_types;
pub mod database;
mod error;
pub mod exports;
mod format_check;
pub mod format_traits;
mod host_analysis;
mod host_type_resolution;
pub mod layout_dependencies;
mod numeric_literals;
mod ownership;
pub use ownership::{
    SharedAccess, SharedProjectionConstraint, SharedProjectionStep, check_shared_projection,
};
pub mod parser;
mod project_analysis;
mod recursive_types;
pub mod semantic;
pub mod standard_library;
mod static_type_check;
mod trait_check;
mod trait_defaults;
pub use trait_defaults::{
    append_bytecode_trait_defaults, append_reachable_bytecode_trait_defaults,
    builtin_default_function_name, builtin_trait_default, specialize_builtin_trait_default,
};
mod type_inference;

pub use rils_syntax::{ast, default, format, lexer, source, token, types};

pub use database::{
    CompilationSession, ModuleData, ModuleGraph, ProjectCacheError, ProjectId, ProjectModuleId,
    ProjectSemanticIndex, ProjectSyntax, SourceDatabase,
};
pub use error::FrontendError;
pub mod source_file;
pub use host_analysis::{
    analyze_module_with_host, analyze_module_with_host_and_declarations,
    analyze_module_with_host_and_declarations_for_editor,
    analyze_program_with_host_and_source_id_and_external_exports, analyze_with_host,
    analyze_with_host_and_source_id_and_external_exports,
};
pub use host_type_resolution::{
    HostTypeResolutionError, HostTypeResolutionResults, HostTypeResolutionView, resolve_host_types,
};
pub use numeric_literals::{NumericLiteralError, concretize_numeric_literal};
pub use parser::{parse, parse_with_capabilities};
pub use project_analysis::{
    ProjectSemanticSnapshot, analyze_project_with_host,
    analyze_project_with_host_and_external_exports, analyze_project_with_host_declarations,
};
pub use rils_builtins::{
    FLOAT_INTRINSICS, INTEGER_INTRINSICS, IntrinsicDeclaration, IntrinsicKind, TypePattern,
    float_method, integer_associated_function, integer_method,
};
pub use rils_syntax::{
    BodyId, DefId, ExprId, FloatType, FunctionSignature, ImplId, IntegerType, ModuleId, PatternId,
    RuntimeValue, SourceFile, SourceId, Span, SymbolId, Type, TypeRefId,
};
pub use rils_syntax::{LexError, ParseCapabilities, ParseError, lex, lex_with_source_id};
pub use semantic::{
    DefMap, DefinitionData, ResolvedCall, SymbolContainer, SymbolKind, TypeckResults,
};

pub mod macros {
    pub use rils_builtins::STANDARD_NATIVE_MACROS;
    pub use rils_syntax::macros::*;
}
