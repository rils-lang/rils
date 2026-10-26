//! Checks the item relationship required by explicit IntoIterator implementations.

use std::collections::{HashMap, HashSet};

use crate::{
    analysis::AnalysisDiagnostic,
    ast::{AssociatedType, Program, Stmt},
    types::Type,
};

struct IteratorItem {
    owner: String,
    parameters: Vec<String>,
    item: Type,
}

pub(super) fn check(
    programs: &[(&[String], &Program)],
    resolver: &crate::semantic::DeclarationTypeResolver,
    diagnostics: &mut Vec<AnalysisDiagnostic>,
) {
    let mut items = Vec::new();
    let mut types = HashSet::new();
    for (module, program) in programs {
        collect(
            &program.statements,
            module,
            resolver,
            &mut items,
            &mut types,
        );
    }
    for (module, program) in programs {
        check_statements(
            &program.statements,
            module,
            resolver,
            &items,
            &types,
            diagnostics,
        );
    }
}

fn collect(
    statements: &[Stmt],
    module: &[String],
    resolver: &crate::semantic::DeclarationTypeResolver,
    items: &mut Vec<IteratorItem>,
    types: &mut HashSet<String>,
) {
    for statement in statements {
        match statement {
            Stmt::Module {
                name,
                statements: Some(children),
                ..
            } => {
                let mut nested = module.to_vec();
                nested.push(name.clone());
                collect(children, &nested, resolver, items, types);
            }
            Stmt::Struct { name, .. } | Stmt::Enum { name, .. } => {
                types.insert(qualify(module, name));
            }
            Stmt::Impl {
                target: Type::Named { name, .. },
                trait_name: Some(trait_name),
                generic_parameters,
                associated_types,
                ..
            } if is_builtin_trait(resolver, module, trait_name, "Iterator") => {
                if let Some(item) = associated_value(associated_types, "Item") {
                    items.push(IteratorItem {
                        owner: resolver.resolve(&Type::named(name), module).to_string(),
                        parameters: generic_parameters
                            .iter()
                            .map(|parameter| parameter.name.clone())
                            .collect(),
                        item: resolver.resolve(item, module),
                    });
                }
            }
            _ => {}
        }
    }
}

fn check_statements(
    statements: &[Stmt],
    module: &[String],
    resolver: &crate::semantic::DeclarationTypeResolver,
    items: &[IteratorItem],
    types: &HashSet<String>,
    diagnostics: &mut Vec<AnalysisDiagnostic>,
) {
    for statement in statements {
        match statement {
            Stmt::Module {
                name,
                statements: Some(children),
                ..
            } => {
                let mut nested = module.to_vec();
                nested.push(name.clone());
                check_statements(children, &nested, resolver, items, types, diagnostics);
            }
            Stmt::Impl {
                trait_name: Some(trait_name),
                associated_types,
                ..
            } if is_builtin_trait(resolver, module, trait_name, "IntoIterator") => {
                let (Some(declared), Some(iterator)) = (
                    associated_value(associated_types, "Item"),
                    associated_value(associated_types, "IntoIter"),
                ) else {
                    continue;
                };
                let declared = resolver.resolve(declared, module);
                let iterator = resolver.resolve(iterator, module);
                let Some(expected) = iterator_item(&iterator, items) else {
                    if let Type::Named { name, .. } = &iterator
                        && (types.contains(&qualify(module, name))
                            || types.contains(name)
                            || crate::standard_library::builtin_type_name(name).is_some())
                    {
                        let span = associated_types
                            .iter()
                            .find(|associated| associated.name == "IntoIter")
                            .expect("declared IntoIter")
                            .span;
                        diagnostics.push(AnalysisDiagnostic::error(
                            format!("IntoIterator::IntoIter `{iterator}` must implement Iterator"),
                            span,
                        ));
                    }
                    continue;
                };
                if declared != expected && expected != Type::Unknown && declared != Type::Unknown {
                    let span = associated_types
                        .iter()
                        .find(|associated| associated.name == "Item")
                        .expect("declared Item")
                        .span;
                    diagnostics.push(AnalysisDiagnostic::error(
                        format!(
                            "IntoIterator::Item must match IntoIter::Item: expected `{expected}`, found `{declared}`"
                        ),
                        span,
                    ));
                }
            }
            _ => {}
        }
    }
}

fn associated_value<'a>(types: &'a [AssociatedType], name: &str) -> Option<&'a Type> {
    types.iter().find(|item| item.name == name)?.value.as_ref()
}

fn iterator_item(iterator: &Type, items: &[IteratorItem]) -> Option<Type> {
    let Type::Named { name, arguments } = iterator else {
        return crate::standard_library::builtin_iterator_item_type(iterator);
    };
    let definition = items.iter().find(|item| item.owner == *name);
    if let Some(definition) = definition {
        let substitutions = definition
            .parameters
            .iter()
            .cloned()
            .zip(arguments.iter().cloned())
            .collect::<HashMap<_, _>>();
        return Some(definition.item.substitute(&substitutions));
    }
    crate::standard_library::builtin_iterator_item_type(iterator)
}

fn qualify(module: &[String], name: &str) -> String {
    if module.is_empty() || name.contains("::") {
        name.to_owned()
    } else {
        format!("{}::{name}", module.join("::"))
    }
}

fn is_builtin_trait(
    resolver: &crate::semantic::DeclarationTypeResolver,
    module: &[String],
    name: &str,
    expected: &str,
) -> bool {
    let ty = resolver.resolve(&Type::named(name), module);
    matches!(ty, Type::Named { name, .. } if !resolver.is_declared_type(&name) && crate::standard_library::builtin_trait_name(&name) == Some(expected))
}
