//! Shared project export collection and re-export queries.
use crate::{
    Type,
    analysis::{DocumentAnalysis, ExternalModuleExport, ExternalTypeField, SymbolKind},
    ast::{Program, Stmt},
};
use std::collections::HashMap;
mod external;
mod resolution;
pub use external::extend_external_functions;
pub use resolution::{module_candidates, resolve_export, resolve_module_path, resolve_reexports};
pub type ExportTable = HashMap<String, Vec<ExternalModuleExport>>;

pub fn join_path(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.into()
    } else {
        format!("{parent}::{name}")
    }
}

pub fn collect_exports(
    program: &Program,
    module_path: &[String],
    analysis: Option<&DocumentAnalysis>,
    include_private: bool,
    output: &mut HashMap<String, Vec<ExternalModuleExport>>,
) {
    let source = program
        .statements
        .iter()
        .find_map(|statement| declaration_export(statement, "", None))
        .and_then(|export| export.span.map(|span| span.source))
        .unwrap_or(crate::SourceId::UNKNOWN);
    let mut parent = String::new();
    for (index, name) in module_path.iter().enumerate() {
        let target = join_path(&parent, name);
        let siblings = output.entry(parent.clone()).or_default();
        if !siblings.iter().any(|export| export.name == *name) {
            siblings.push(ExternalModuleExport {
                name: name.clone(),
                target_module: Some(target.clone()),
                span: Some(crate::Span::in_source(
                    if index + 1 == module_path.len() {
                        source
                    } else {
                        crate::SourceId::UNKNOWN
                    },
                    0,
                    0,
                )),
                external_function: None,
                definition_id: None,
                kind: SymbolKind::Module,
                inferred_type: None,
                detail: Some(format!("module {target}")),
                module_path: parent.clone(),
                fields: Vec::new(),
            });
        }
        parent = target;
    }
    collect_statements(
        &program.statements,
        module_path,
        analysis,
        include_private,
        output,
    );
    mark_language_functions(output, program);
}

pub(crate) fn mark_language_functions(exports: &mut ExportTable, program: &Program) {
    for (module, members) in exports {
        for export in members {
            if export.kind == SymbolKind::Function
                && export.span.is_some_and(|span| {
                    program.language_declaration_spans.iter().any(|region| {
                        region.source == span.source
                            && region.start <= span.start
                            && span.end <= region.end
                    })
                })
                && let Some(declaration) =
                    rils_builtins::builtin_function(&join_path(module, &export.name))
            {
                export.external_function = Some(crate::analysis::ExternalFunction::Builtin(
                    declaration.path.into(),
                ));
            }
        }
    }
}

pub fn collect_statements(
    statements: &[Stmt],
    module_path: &[String],
    analysis: Option<&DocumentAnalysis>,
    include_private: bool,
    output: &mut HashMap<String, Vec<ExternalModuleExport>>,
) {
    let path = module_path.join("::");
    let exports = output.entry(path.clone()).or_default();
    for statement in statements {
        let public = statement
            .visibility()
            .is_some_and(|visibility| visibility.is_public());
        if (public || include_private)
            && let Some(export) = declaration_export(statement, &path, analysis)
        {
            exports.push(export);
        }
    }
    for statement in statements {
        if let Stmt::Enum {
            name,
            generic_parameters,
            variants,
            visibility,
            ..
        } = statement
            && (visibility.is_public() || include_private)
        {
            let owner = join_path(&path, name);
            let arguments = generic_parameters
                .iter()
                .map(|parameter| Type::Variable(parameter.name.clone()))
                .collect::<Vec<_>>();
            let result = Type::Named {
                name: owner.clone(),
                arguments,
            };
            let members = output.entry(owner.clone()).or_default();
            for variant in variants {
                let (name, span, ty) = match variant {
                    crate::ast::EnumVariant::Unit { name, span, .. } => {
                        (name, *span, Some(result.clone()))
                    }
                    crate::ast::EnumVariant::Tuple {
                        name, span, fields, ..
                    } => (
                        name,
                        *span,
                        Some(Type::function(fields.clone(), result.clone())),
                    ),
                    crate::ast::EnumVariant::Record { name, span, .. } => (name, *span, None),
                };
                let span = if span.start == span.end {
                    span
                } else {
                    crate::Span::in_source(span.source, span.start, span.start + name.len())
                };
                members.push(ExternalModuleExport {
                    name: name.clone(),
                    target_module: None,
                    span: Some(span),
                    external_function: None,
                    definition_id: analysis.and_then(|analysis| analysis.def_map.resolution(span)),
                    kind: SymbolKind::Variant,
                    inferred_type: ty,
                    detail: Some(format!("variant {owner}::{name}")),
                    module_path: owner.clone(),
                    fields: Vec::new(),
                });
            }
        }
        if let Stmt::Module {
            name,
            statements: Some(children),
            ..
        } = statement
        {
            let mut child_path = module_path.to_vec();
            child_path.push(name.clone());
            collect_statements(children, &child_path, analysis, false, output);
        }
    }
}

fn declaration_export(
    statement: &Stmt,
    module_path: &str,
    analysis: Option<&DocumentAnalysis>,
) -> Option<ExternalModuleExport> {
    let (name, span, kind, inferred_type, fields) = match statement {
        Stmt::Function {
            name,
            name_span,
            parameters,
            return_type,
            ..
        } => (
            name,
            *name_span,
            SymbolKind::Function,
            Some(Type::function(
                parameters
                    .iter()
                    .map(|parameter| parameter.type_annotation.clone().unwrap_or(Type::Unknown))
                    .collect(),
                return_type.clone().unwrap_or(Type::Unknown),
            )),
            Vec::new(),
        ),
        Stmt::Struct {
            name,
            name_span,
            fields,
            ..
        } => (
            name,
            *name_span,
            SymbolKind::Type,
            None,
            fields
                .iter()
                .map(|field| ExternalTypeField {
                    name: field.name.clone(),
                    span: field.span,
                    ty: field.type_annotation.clone(),
                })
                .collect(),
        ),
        Stmt::Enum {
            name, name_span, ..
        }
        | Stmt::TypeAlias {
            name, name_span, ..
        } => (name, *name_span, SymbolKind::Type, None, Vec::new()),
        Stmt::Trait {
            name, name_span, ..
        } => (name, *name_span, SymbolKind::Trait, None, Vec::new()),
        Stmt::Module {
            name, name_span, ..
        } => (name, *name_span, SymbolKind::Module, None, Vec::new()),
        _ => return None,
    };
    let symbol = analysis.and_then(|analysis| {
        analysis
            .symbols
            .iter()
            .find(|symbol| symbol.is_definition && symbol.span == span)
    });
    Some(ExternalModuleExport {
        name: name.clone(),
        target_module: (kind == SymbolKind::Module).then(|| join_path(module_path, name)),
        span: Some(span),
        external_function: None,
        definition_id: analysis.and_then(|analysis| analysis.def_map.resolution(span)),
        kind,
        inferred_type: symbol
            .and_then(|symbol| symbol.inferred_type.clone())
            .or(inferred_type),
        detail: symbol.and_then(|symbol| symbol.detail.clone()),
        module_path: module_path.to_owned(),
        fields,
    })
}
