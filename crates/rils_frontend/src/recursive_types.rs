//! Inline layout dependencies shared by the analyzer and compiler.
use std::collections::HashMap;

use crate::{Type, analysis::AnalysisDiagnostic, ast::Program, semantic::DeclarationTypeResolver};

mod declarations;

#[derive(Clone, Debug)]
struct Field {
    label: String,
    span: crate::Span,
    ty: Type,
}

#[derive(Clone, Debug)]
struct Definition {
    parameters: Vec<String>,
    fields: Vec<Field>,
}

/// Resolved declarations from every module, including previous Engine evaluations.
#[derive(Clone, Debug, Default)]
pub(crate) struct InlineLayouts {
    definitions: HashMap<String, Definition>,
}

impl InlineLayouts {
    pub(crate) fn instantiated_fields(&self, ty: &Type) -> Vec<(String, Type)> {
        let Type::Named { name, arguments } = ty else {
            return Vec::new();
        };
        let Some(declaration) = self.definitions.get(name) else {
            return Vec::new();
        };
        let bindings = declaration
            .parameters
            .iter()
            .cloned()
            .zip(arguments.iter().cloned())
            .collect();
        declaration
            .fields
            .iter()
            .map(|field| (field.label.clone(), field.ty.substitute(&bindings)))
            .collect()
    }

    pub(crate) fn extend(&mut self, next: Self) {
        self.definitions.extend(next.definitions);
    }
}

pub(crate) fn collect(
    programs: &[(&[String], &Program)],
    resolver: &DeclarationTypeResolver,
) -> InlineLayouts {
    let mut result = InlineLayouts::default();
    for (module, program) in programs {
        declarations::visit(program, module, resolver, &mut |name, definition| {
            result.definitions.insert(name, definition);
        });
    }
    result
}

pub(crate) fn analyze(
    program: &Program,
    resolver: &DeclarationTypeResolver,
    module_path: &[String],
) -> Vec<AnalysisDiagnostic> {
    let mut declarations = crate::layout_dependencies::LayoutDeclarations::default();
    for (name, definition) in &resolver.inline_layouts().definitions {
        declarations.define(
            name.clone(),
            definition.parameters.clone(),
            definition
                .fields
                .iter()
                .map(|field| field.ty.clone())
                .collect(),
        );
    }
    let graph = declarations.dependencies();
    let mut diagnostics = Vec::new();
    // Report only fields in this analysis unit, using dependencies from all files.
    declarations::visit(program, module_path, resolver, &mut |name, definition| {
        for field in definition.fields {
            if graph.reaches(&field.ty, &name) {
                diagnostics.push(AnalysisDiagnostic::error(
                    format!("recursive field `{}` has infinite inline size; use `Box<T>` or another heap-backed container for indirection", field.label),
                    field.span,
                ));
            }
        }
    });
    diagnostics
}
