//! Complete source defaults once the project module graph is available.
use super::*;
use crate::{ModuleGraph, ProjectSyntax, SourceDatabase};

pub(crate) fn expand_project(
    syntax: &mut ProjectSyntax,
    modules: &ModuleGraph,
    sources: &SourceDatabase,
) {
    let mut units = vec![(Vec::new(), syntax.root_program())];
    units.extend(syntax.modules().filter_map(|(id, program)| {
        let module = modules.module(id)?;
        Some((
            module
                .path
                .split("::")
                .filter(|part| !part.is_empty())
                .map(str::to_owned)
                .collect(),
            program.clone(),
        ))
    }));
    let resolver = crate::semantic::DeclarationTypeResolver::from_programs(
        units
            .iter()
            .map(|(path, program)| (path.as_slice(), program)),
    );
    let mut defaults = builtin_defaults().clone();
    let mut spans = HashMap::new();
    for (path, program) in &units {
        collect_local_defaults(&program.statements, path, &mut defaults, &mut spans);
    }
    let tokens = sources.syntax_tokens().cloned().collect::<Vec<_>>();
    let expand = |program: &mut Program, path: &[String]| {
        remove_source_defaults(&mut program.statements);
        expand_statements(
            &mut program.statements,
            &defaults,
            &spans,
            &resolver,
            path,
            &tokens,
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
