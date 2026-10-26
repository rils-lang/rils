use super::CopyTypes;
use crate::{
    Type,
    analysis::AnalysisDiagnostic,
    ast::{EnumVariant, Program, Stmt},
    semantic::DeclarationTypeResolver,
};

pub(crate) fn collect(
    programs: &[(&[String], &Program)],
    resolver: &DeclarationTypeResolver,
) -> CopyTypes {
    let mut result = CopyTypes::default();
    for (module, program) in programs {
        visit(&program.statements, module, &mut |statement, module| {
            let (name, parameters, fields) = match statement {
                Stmt::Struct {
                    name,
                    generic_parameters,
                    fields,
                    ..
                } => (
                    name,
                    generic_parameters,
                    fields
                        .iter()
                        .map(|field| field.type_annotation.clone())
                        .collect::<Vec<_>>(),
                ),
                Stmt::Enum {
                    name,
                    generic_parameters,
                    variants,
                    ..
                } => (
                    name,
                    generic_parameters,
                    variants
                        .iter()
                        .flat_map(|variant| match variant {
                            EnumVariant::Unit { .. } => vec![],
                            EnumVariant::Tuple { fields, .. } => fields.clone(),
                            EnumVariant::Record { fields, .. } => fields
                                .iter()
                                .map(|field| field.type_annotation.clone())
                                .collect(),
                        })
                        .collect(),
                ),
                _ => return,
            };
            let qualified = module
                .iter()
                .map(String::as_str)
                .chain([name.as_str()])
                .collect::<Vec<_>>()
                .join("::");
            result.define(
                qualified,
                parameters
                    .iter()
                    .map(|parameter| parameter.name.clone())
                    .collect(),
                fields
                    .iter()
                    .map(|field| resolver.resolve(field, module))
                    .collect(),
            );
        });
    }
    result
}

pub(crate) fn validate(
    program: &Program,
    module: &[String],
    resolver: &DeclarationTypeResolver,
) -> Vec<AnalysisDiagnostic> {
    let mut diagnostics = vec![];
    visit(&program.statements, module, &mut |statement, module| {
        if let Stmt::Impl {
            trait_name: Some(trait_name),
            target,
            span,
            generic_parameters,
            ..
        } = statement
            && is_copy_trait(trait_name, module, resolver)
        {
            let target = resolver.resolve(target, module);
            if !resolver.copy_types().is_unconditional_target(&target) {
                diagnostics.push(AnalysisDiagnostic::error(
                    "specialized Copy implementations are not supported yet",
                    *span,
                ));
                return;
            }
            let assumptions = generic_parameters
                .iter()
                .map(|parameter| {
                    (
                        parameter.name.clone(),
                        Type::BoundVariable {
                            name: parameter.name.clone(),
                            bounds: parameter
                                .bounds
                                .iter()
                                .map(|bound| resolver.resolve(bound, module))
                                .collect(),
                        },
                    )
                })
                .collect();
            let target = target.substitute(&assumptions);
            if !resolver.copy_fields_eligible(&target) {
                diagnostics.push(AnalysisDiagnostic::error(
                    format!("`{target}` cannot implement Copy because it contains non-Copy fields"),
                    *span,
                ));
            }
            if !resolver.implements_trait(&target, "Clone") {
                diagnostics.push(AnalysisDiagnostic::error(format!("type `{target}` must implement supertrait `Clone` before implementing `Copy`"), *span));
            }
        }
    });
    diagnostics
}

fn is_copy_trait(name: &str, module: &[String], resolver: &DeclarationTypeResolver) -> bool {
    is_builtin_trait(name, "Copy", module, resolver)
}

fn is_builtin_trait(
    name: &str,
    expected: &str,
    module: &[String],
    resolver: &DeclarationTypeResolver,
) -> bool {
    let Type::Named { name, .. } = resolver.resolve(
        &Type::Named {
            name: name.into(),
            arguments: vec![],
        },
        module,
    ) else {
        return false;
    };
    (name == expected || name == format!("core::clone::{expected}"))
        && !resolver.is_declared_type(&name)
}

fn visit(statements: &[Stmt], module: &[String], callback: &mut impl FnMut(&Stmt, &[String])) {
    for statement in statements {
        callback(statement, module);
        if let Stmt::Module {
            name,
            statements: Some(children),
            ..
        } = statement
        {
            let mut path = module.to_vec();
            path.push(name.clone());
            visit(children, &path, callback);
        }
    }
}
