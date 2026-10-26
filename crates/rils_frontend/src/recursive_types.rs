//! Recursive nominal type checks shared by the analyzer and compiler.
use std::collections::{HashMap, HashSet};

use rils_syntax::{
    ast::{NamedField, Program, Stmt},
    types::Type,
};

use crate::{analysis::AnalysisDiagnostic, semantic::DeclarationTypeResolver};

struct Field<'a> {
    declaration: &'a NamedField,
    ty: Type,
}

/// Reject inline recursive structs. Heap-backed handles and containers have a
/// fixed-size representation, so they terminate the inline size calculation.
pub(crate) fn analyze(
    program: &Program,
    resolver: &DeclarationTypeResolver,
    module_path: &[String],
) -> Vec<AnalysisDiagnostic> {
    let mut fields = HashMap::new();
    collect_structs(
        &program.statements,
        &mut module_path.to_vec(),
        resolver,
        &mut fields,
    );
    let mut diagnostics = Vec::new();
    for (name, declarations) in &fields {
        for field in declarations {
            if reaches_inline_cycle(&field.ty, name, &fields, &mut HashSet::new()) {
                diagnostics.push(AnalysisDiagnostic::error(
                    format!("recursive field `{}` has infinite inline size; use `Box<T>` or another heap-backed container for indirection", field.declaration.name),
                    field.declaration.span,
                ));
            }
        }
    }
    diagnostics
}

fn collect_structs<'a>(
    statements: &'a [Stmt],
    module_path: &mut Vec<String>,
    resolver: &DeclarationTypeResolver,
    fields: &mut HashMap<String, Vec<Field<'a>>>,
) {
    for statement in statements {
        match statement {
            Stmt::Struct {
                name,
                fields: members,
                ..
            } => {
                let name = crate::exports::join_path(&module_path.join("::"), name);
                let members = members
                    .iter()
                    .map(|declaration| Field {
                        declaration,
                        ty: resolver.resolve(&declaration.type_annotation, module_path),
                    })
                    .collect();
                fields.insert(name, members);
            }
            Stmt::Module {
                name,
                statements: Some(children),
                ..
            } => {
                module_path.push(name.clone());
                collect_structs(children, module_path, resolver, fields);
                module_path.pop();
            }
            _ => {}
        }
    }
}

fn reaches_inline_cycle(
    ty: &Type,
    root: &str,
    fields: &HashMap<String, Vec<Field<'_>>>,
    visiting: &mut HashSet<String>,
) -> bool {
    match ty {
        Type::Named { name, .. } => {
            if name == root || !visiting.insert(name.clone()) {
                return name == root;
            }
            let result = fields.get(name).is_some_and(|members| {
                members
                    .iter()
                    .any(|field| reaches_inline_cycle(&field.ty, root, fields, visiting))
            });
            visiting.remove(name);
            result
        }
        Type::Option(inner) => reaches_inline_cycle(inner, root, fields, visiting),
        // References have a fixed-size pointer representation. Direct
        // reference fields are checked separately by the ownership rules.
        Type::Reference { .. } => false,
        Type::Result(ok, error) => {
            reaches_inline_cycle(ok, root, fields, visiting)
                || reaches_inline_cycle(error, root, fields, visiting)
        }
        Type::Array { element, .. } => reaches_inline_cycle(element, root, fields, visiting),
        Type::Tuple(elements) => elements
            .iter()
            .any(|element| reaches_inline_cycle(element, root, fields, visiting)),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::super::analysis;

    #[test]
    fn rejects_inline_recursive_structs() {
        let result = analysis::analyze("struct Node { next: Option<Node> }");
        assert!(
            result
                .unwrap()
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("infinite inline size"))
        );
    }

    #[test]
    fn accepts_box_indirected_recursive_structs() {
        let result = analysis::analyze(
            "struct Node { next: Option<Box<Node>> }\nlet value: Node = Node { next: None };",
        );
        assert!(result.unwrap().diagnostics.is_empty());
    }

    #[test]
    fn accepts_vec_indirected_recursive_structs() {
        let result = analysis::analyze("struct Node { children: Vec<Node> }");
        assert!(result.unwrap().diagnostics.is_empty());
    }

    #[test]
    fn accepts_reference_counted_indirected_recursive_structs() {
        for source in [
            "struct Node { next: Option<Rc<Node>> }",
            "struct Node { next: Option<Weak<Node>> }",
        ] {
            let result = analysis::analyze(source);
            assert!(result.unwrap().diagnostics.is_empty(), "{source}");
        }
    }

    #[test]
    fn accepts_map_indirected_recursive_structs() {
        let result = analysis::analyze("struct Node { children: HashMap<string, Node> }");
        assert!(result.unwrap().diagnostics.is_empty());
    }

    #[test]
    fn still_rejects_inline_array_recursive_structs() {
        let result = analysis::analyze("struct Node { children: [Node; 1] }");
        assert!(
            result
                .unwrap()
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("infinite inline size"))
        );
    }
}
