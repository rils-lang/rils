//! Collect resolved fields without instantiating recursive generic types.
use super::*;
use crate::ast::{EnumVariant, Stmt};

pub(super) fn visit(
    program: &Program,
    module: &[String],
    resolver: &DeclarationTypeResolver,
    callback: &mut impl FnMut(String, Definition),
) {
    visit_statements(&program.statements, module, resolver, callback);
}

fn visit_statements(
    statements: &[Stmt],
    module: &[String],
    resolver: &DeclarationTypeResolver,
    callback: &mut impl FnMut(String, Definition),
) {
    for statement in statements {
        let (name, parameters, mut fields) = match statement {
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
                    .map(|field| Field {
                        label: field.name.clone(),
                        span: field.span,
                        ty: field.type_annotation.clone(),
                    })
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
                        EnumVariant::Unit { .. } => Vec::new(),
                        EnumVariant::Tuple { name, fields, span } => fields
                            .iter()
                            .enumerate()
                            .map(|(index, ty)| Field {
                                label: format!("{name}.{index}"),
                                span: *span,
                                ty: ty.clone(),
                            })
                            .collect(),
                        EnumVariant::Record { name, fields, .. } => fields
                            .iter()
                            .map(|field| Field {
                                label: format!("{name}.{}", field.name),
                                span: field.span,
                                ty: field.type_annotation.clone(),
                            })
                            .collect(),
                    })
                    .collect(),
            ),
            Stmt::Module {
                name,
                statements: Some(children),
                ..
            } => {
                let mut path = module.to_vec();
                path.push(name.clone());
                visit_statements(children, &path, resolver, callback);
                continue;
            }
            _ => continue,
        };
        for field in &mut fields {
            field.ty = resolver.resolve(&field.ty, module);
        }
        callback(
            crate::exports::join_path(&module.join("::"), name),
            Definition {
                parameters: parameters
                    .iter()
                    .map(|parameter| parameter.name.clone())
                    .collect(),
                fields,
            },
        );
    }
}
