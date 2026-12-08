//! Declaration keys come from syntax owners, never from offsets or display text.
use crate::{
    Span,
    ast::{AssociatedType, EnumVariant, NamedField, Program, Stmt},
};

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub(super) struct Key(pub Vec<(&'static str, String)>);

pub(super) struct Declaration {
    pub key: Key,
    pub span: Span,
    pub implementation: bool,
}

pub(super) fn collect(program: &Program) -> Vec<Declaration> {
    let mut result = Vec::new();
    statements(&program.statements, &Key(Vec::new()), &mut result);
    result
}

fn add(
    result: &mut Vec<Declaration>,
    owner: &Key,
    kind: &'static str,
    name: &str,
    span: Span,
) -> Key {
    let mut key = owner.clone();
    key.0.push((kind, name.into()));
    if span.source != crate::SourceId::UNKNOWN
        && !span.source.is_generated()
        && span.start != span.end
    {
        result.push(Declaration {
            key: key.clone(),
            span,
            implementation: kind == "impl",
        });
    }
    key
}

fn fields<'a>(
    fields: impl IntoIterator<Item = &'a NamedField>,
    owner: &Key,
    result: &mut Vec<Declaration>,
) {
    for field in fields {
        add(result, owner, "field", &field.name, field.span);
    }
}

fn associated(types: &[AssociatedType], owner: &Key, result: &mut Vec<Declaration>) {
    for ty in types {
        add(result, owner, "associated", &ty.name, ty.name_span);
    }
}

fn statements(statements: &[Stmt], owner: &Key, result: &mut Vec<Declaration>) {
    for statement in statements {
        match statement {
            Stmt::Module {
                name,
                name_span,
                statements: children,
                ..
            } => {
                let owner = add(result, owner, "module", name, *name_span);
                if let Some(children) = children {
                    self::statements(children, &owner, result);
                }
            }
            Stmt::Let { kind, pattern, .. } if *kind != crate::ast::BindingKind::Local => {
                if let Some((name, name_span, _)) = pattern.simple_binding() {
                    let key = if matches!(kind, crate::ast::BindingKind::Const(_)) {
                        "const"
                    } else {
                        "static"
                    };
                    add(result, owner, key, name, name_span);
                }
            }
            Stmt::Function {
                name, name_span, ..
            } => {
                add(result, owner, "function", name, *name_span);
            }
            Stmt::Struct {
                name,
                name_span,
                fields: members,
                ..
            } => {
                let owner = add(result, owner, "struct", name, *name_span);
                fields(members.iter().map(|field| &field.field), &owner, result);
            }
            Stmt::Enum {
                name,
                name_span,
                variants,
                ..
            } => {
                let owner = add(result, owner, "enum", name, *name_span);
                for variant in variants {
                    let (name, span) = match variant {
                        EnumVariant::Unit { name, span }
                        | EnumVariant::Tuple { name, span, .. }
                        | EnumVariant::Record { name, span, .. } => (name, span),
                    };
                    let span = Span::in_source(span.source, span.start, span.start + name.len());
                    let owner = add(result, &owner, "variant", name, span);
                    if let EnumVariant::Record {
                        fields: members, ..
                    } = variant
                    {
                        fields(members, &owner, result);
                    }
                }
            }
            Stmt::TypeAlias {
                name, name_span, ..
            } => {
                add(result, owner, "alias", name, *name_span);
            }
            Stmt::Trait {
                name,
                name_span,
                associated_types,
                methods,
                ..
            } => {
                let owner = add(result, owner, "trait", name, *name_span);
                associated(associated_types, &owner, result);
                for method in methods {
                    add(result, &owner, "method", &method.name, method.name_span);
                }
            }
            Stmt::Impl {
                generic_parameters,
                target,
                trait_name,
                trait_arguments,
                associated_types,
                methods,
                span,
            } => {
                // Preserve the complete declared header, including conditional impls.
                // Header changes conservatively create a new owner. Equal headers
                // are ambiguous; the registry refuses to match their subtrees.
                let parameters = generic_parameters
                    .iter()
                    .map(|p| (p.is_const, &p.name, &p.bounds, &p.default))
                    .collect::<Vec<_>>();
                let header =
                    format!("{parameters:?}:{trait_name:?}:{trait_arguments:?}:{target:?}");
                let owner = add(result, owner, "impl", &header, *span);
                associated(associated_types, &owner, result);
                for method in methods {
                    add(result, &owner, "method", &method.name, method.name_span);
                }
            }
            // Local bindings and declarations are owned by a body revision.
            _ => {}
        }
    }
}
