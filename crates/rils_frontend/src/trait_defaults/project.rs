//! Complete source defaults once the project module graph is available.
use super::*;
use crate::{ModuleGraph, ProjectSyntax, SourceDatabase};

pub(crate) fn expand_project(
    syntax: &mut ProjectSyntax,
    modules: &ModuleGraph,
    sources: &SourceDatabase,
) {
    let root = (syntax.roots().len() != 0).then(|| syntax.root_program());
    let mut module_paths: Vec<(Vec<String>, &Program)> = Vec::new();
    if let Some(root) = root.as_ref() {
        module_paths.push((Vec::new(), root));
    }
    for (id, program) in syntax.modules() {
        if let Some(module) = modules.module(id) {
            let path = module
                .path
                .split("::")
                .filter(|part| !part.is_empty())
                .map(str::to_owned)
                .collect();
            module_paths.push((path, program));
        }
    }
    let resolver = crate::semantic::DeclarationTypeResolver::from_programs(
        module_paths
            .iter()
            .map(|(path, program)| (path.as_slice(), *program)),
    );
    let mut defaults = builtin_defaults().clone();
    let mut spans = HashMap::new();
    for (path, program) in &module_paths {
        collect_local_defaults(&program.statements, path, &mut defaults, &mut spans);
    }
    let tokens_for_source = |source: rils_syntax::SourceId| sources.source_syntax_tokens(source);
    let expand = |program: &mut Program, path: &[String]| {
        remove_source_defaults(&mut program.statements);
        expand_statements(
            &mut program.statements,
            &defaults,
            &spans,
            &resolver,
            path,
            &tokens_for_source,
            &mut program.generated_sources,
        );
    };
    for program in syntax.roots_mut() {
        expand(program, &[]);
    }
    for (id, program) in syntax.modules_mut() {
        if let Some(module) = modules.module(id) {
            let path = module
                .path
                .split("::")
                .filter(|part| !part.is_empty())
                .map(str::to_owned)
                .collect::<Vec<_>>();
            expand(program, &path);
        }
    }
}

fn remove_source_defaults(statements: &mut [Stmt]) {
    for statement in statements {
        match statement {
            Stmt::Impl { methods, .. } => {
                methods.retain(|method| method.definition_module.is_none())
            }
            Stmt::Module {
                statements: Some(children),
                ..
            } => remove_source_defaults(children),
            _ => {}
        }
    }
}
