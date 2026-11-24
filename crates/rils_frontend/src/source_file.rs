//! File roles are determined from the expanded outermost statements.
use crate::{
    Span,
    analysis::AnalysisDiagnostic,
    ast::{Block, Expr, Program, Stmt, Visibility},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    Library,
    Script,
}

const SCRIPT_ENTRY: &str = "#script_entry";

fn is_item(statement: &Stmt) -> bool {
    matches!(
        statement,
        Stmt::Module { .. }
            | Stmt::Use { .. }
            | Stmt::Function { .. }
            | Stmt::Struct { .. }
            | Stmt::Enum { .. }
            | Stmt::TypeAlias { .. }
            | Stmt::Impl { .. }
            | Stmt::Trait { .. }
    )
}

pub fn kind(program: &Program) -> FileKind {
    if program.statements.iter().all(is_item) {
        FileKind::Library
    } else {
        FileKind::Script
    }
}

pub fn has_entry(program: &Program) -> bool {
    kind(program) == FileKind::Script
        || program
            .statements
            .iter()
            .any(|statement| matches!(statement, Stmt::Function { name, .. } if name == "main"))
}

/// Keep script locals in one lexical body. Item bodies retain their defining module.
pub fn prepare_entry(
    program: &mut Program,
    source: crate::SourceId,
    standalone: bool,
) -> Result<(), AnalysisDiagnostic> {
    let script = kind(program) == FileKind::Script;
    let mut entry = None;
    for statement in &program.statements {
        if let Stmt::Function {
            name,
            parameters,
            generic_parameters,
            name_span,
            ..
        } = statement
            && name == "main"
        {
            if script {
                return Err(AnalysisDiagnostic::error(
                    "a script cannot combine top-level executable statements with `fn main()`",
                    *name_span,
                ));
            }
            if entry.is_some() {
                return Err(AnalysisDiagnostic::error(
                    "entry contains more than one `fn main()`",
                    *name_span,
                ));
            }
            if !parameters.is_empty() || !generic_parameters.is_empty() {
                return Err(AnalysisDiagnostic::error(
                    "entry `fn main()` must have no parameters or generic parameters",
                    *name_span,
                ));
            }
            entry = Some(*name_span);
        }
    }
    let start = Span::in_source(source, 0, 0);
    if script {
        let (items, statements): (Vec<_>, Vec<_>) = std::mem::take(&mut program.statements)
            .into_iter()
            .partition(is_item);
        program.statements = items;
        let body = Block {
            span: statements
                .first()
                .unwrap()
                .span()
                .merge(statements.last().unwrap().span()),
            statements,
        };
        let generated = crate::trait_defaults::generated_source_id(
            "script",
            "entry",
            source,
            &mut program.generated_sources,
        );
        let name_span = Span::in_source(generated, 0, SCRIPT_ENTRY.len());
        program.statements.push(Stmt::Function {
            visibility: Visibility::Private,
            attributes: vec![],
            name: SCRIPT_ENTRY.into(),
            name_span,
            generic_parameters: vec![],
            parameters: vec![],
            return_type: None,
            span: body.span,
            body,
        });
        entry = Some(name_span);
    }
    let span = entry.ok_or_else(|| {
        AnalysisDiagnostic::error(
            "a library selected for execution must define a zero-parameter `fn main()`",
            program.statements.first().map(Stmt::span).unwrap_or(start),
        )
    })?;
    if standalone {
        program.statements.push(Stmt::Expr {
            expression: Expr::Call {
                callee: Box::new(Expr::Variable {
                    name: if script { SCRIPT_ENTRY } else { "main" }.into(),
                    span,
                }),
                arguments: vec![],
                span,
            },
            terminated: false,
        });
    }
    Ok(())
}

/// Resolve the exact outer declaration selected by the loader, including a prelude root.
pub fn project_entry(
    index: &crate::ProjectSemanticIndex,
    syntax: &crate::ProjectSyntax,
    analysis: &crate::analysis::DocumentAnalysis,
) -> Result<Option<crate::DefId>, AnalysisDiagnostic> {
    let Some(source) = index.entry_source() else {
        return Ok(None);
    };
    let mut programs = syntax.roots().chain(
        index
            .module(source)
            .and_then(|module| syntax.module(module.id)),
    );
    let name_span = programs.find_map(|program| {
        program
            .statements
            .iter()
            .find_map(|statement| match statement {
                Stmt::Function {
                    name,
                    name_span,
                    span,
                    ..
                } if span.source == source && (name == "main" || name == SCRIPT_ENTRY) => {
                    Some(*name_span)
                }
                _ => None,
            })
    });
    let entry = name_span.and_then(|span| {
        analysis
            .def_map
            .definitions()
            .find(|definition| {
                definition.span == span && definition.kind == crate::SymbolKind::Function
            })
            .map(|definition| definition.id)
    });
    entry.map(Some).ok_or_else(|| {
        AnalysisDiagnostic::error(
            "entry definition was not preserved during analysis",
            name_span.unwrap_or(Span::in_source(source, 0, 0)),
        )
    })
}

/// The longest matching file module owns a qualified path. Directory modules
/// and libraries shadow outer candidates just like executable source files.
#[derive(Clone, Debug, Default)]
pub(crate) struct FileModules(
    std::collections::BTreeMap<String, Option<(crate::SourceId, String)>>,
);

impl FileModules {
    pub(crate) fn new(
        graph: &crate::ModuleGraph,
        scripts: &std::collections::BTreeMap<String, String>,
    ) -> Self {
        Self(
            graph
                .modules()
                .map(|module| {
                    let script = module
                        .source
                        .and_then(|id| Some((id, scripts.get(&module.path)?.clone())));
                    (module.path.clone(), script)
                })
                .collect(),
        )
    }

    pub(crate) fn is_script(&self, path: &[String]) -> bool {
        self.0.get(&path.join("::")).is_some_and(Option::is_some)
    }

    pub(crate) fn script_at_path(
        &self,
        module: &[String],
        path: &[String],
        span: Span,
    ) -> Option<AnalysisDiagnostic> {
        if self.0.is_empty() {
            return None;
        }
        let candidates = crate::exports::module_candidates(module, path);
        let current = module.join("::");
        for (index, candidate) in candidates.iter().enumerate() {
            let mut prefix = candidate.as_str();
            while !prefix.is_empty() {
                if index == 0 && candidates.len() > 1 && prefix == current {
                    break;
                }
                if let Some(file) = self.0.get(prefix) {
                    return file.as_ref().and_then(|(source, file)| {
                        (*source != span.source).then(|| {
                            AnalysisDiagnostic::error(
                                format!("cannot import script `{file}` as a module"),
                                span,
                            )
                        })
                    });
                }
                let Some((parent, _)) = prefix.rsplit_once("::") else {
                    break;
                };
                prefix = parent;
            }
        }
        None
    }
}
