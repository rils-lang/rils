//! Locality and uncovered parameters, independent of runtime storage.
use crate::Type;

fn transparent_inner<'a>(ty: &'a Type, local: &dyn Fn(&str) -> bool) -> Option<&'a Type> {
    match ty {
        Type::Reference { inner, .. } => Some(inner),
        Type::Named { name, arguments } if !local(name) && arguments.len() == 1 => {
            crate::standard_library::builtin_owner_name(ty)
                .and_then(rils_builtins::builtin)
                .filter(|declaration| declaration.fundamental)
                .map(|_| &arguments[0])
        }
        _ => None,
    }
}

fn local_type(ty: &Type, local: &dyn Fn(&str) -> bool) -> bool {
    matches!(ty, Type::Named { name, .. } if local(name))
        || transparent_inner(ty, local).is_some_and(|inner| local_type(inner, local))
}

fn uncovered(ty: &Type, local: &dyn Fn(&str) -> bool) -> bool {
    matches!(ty, Type::Variable(_) | Type::BoundVariable { .. })
        || transparent_inner(ty, local).is_some_and(|inner| uncovered(inner, local))
}

pub(super) fn permits(target: &Type, arguments: &[Type], local: &dyn Fn(&str) -> bool) -> bool {
    for ty in std::iter::once(target).chain(arguments) {
        if local_type(ty, local) {
            return true;
        }
        if uncovered(ty, local) {
            return false;
        }
    }
    false
}

pub(super) fn inherent_target(target: &Type, local: &dyn Fn(&str) -> bool) -> bool {
    matches!(target, Type::Named { name, .. } if local(name))
}

pub(super) fn check_inherent_targets(
    program: &crate::ast::Program,
    module: &[String],
    resolver: &crate::semantic::DeclarationTypeResolver,
    hosts: &std::collections::HashSet<String>,
    result: &mut super::TraitCheckResult,
) {
    fn visit(
        statements: &[crate::ast::Stmt],
        module: &[String],
        program: &crate::ast::Program,
        resolver: &crate::semantic::DeclarationTypeResolver,
        hosts: &std::collections::HashSet<String>,
        result: &mut super::TraitCheckResult,
    ) {
        for statement in statements {
            match statement {
                crate::ast::Stmt::Module {
                    name,
                    statements: Some(children),
                    ..
                } => {
                    let mut module = module.to_vec();
                    module.push(name.clone());
                    visit(children, &module, program, resolver, hosts, result);
                }
                crate::ast::Stmt::Impl {
                    target,
                    trait_name: None,
                    span,
                    ..
                } => {
                    let trusted = program.language_declaration_spans.iter().any(|owner| {
                        owner.source == span.source
                            && owner.start <= span.start
                            && span.end <= owner.end
                    });
                    let target = resolver.resolve(target, module);
                    if !trusted
                        && !inherent_target(&target, &|name| {
                            resolver.is_declared_type(name) && !hosts.contains(name)
                        })
                    {
                        result.coherence_error(crate::analysis::AnalysisDiagnostic::error(
                            "inherent impl requires a nominal type declared in the current project; use a local trait to extend an external type", *span));
                    }
                }
                _ => {}
            }
        }
    }
    visit(
        &program.statements,
        module,
        program,
        resolver,
        hosts,
        result,
    );
}
