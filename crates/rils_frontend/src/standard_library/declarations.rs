//! Shared structural declarations consumed by both execution backends.
use std::{collections::HashMap, sync::OnceLock};

use crate::{
    ast::{EnumVariant, GenericParameter, NamedField},
    source::Span,
};

#[derive(Clone)]
pub struct BuiltinStructDeclaration {
    pub name: &'static str,
    pub opaque_native: bool,
    pub generic_parameters: Vec<GenericParameter>,
    pub fields: Vec<NamedField>,
    pub associated_types: HashMap<(String, String), crate::types::Type>,
}

#[derive(Clone)]
pub struct BuiltinEnumDeclaration {
    pub name: &'static str,
    pub generic_parameters: Vec<GenericParameter>,
    pub variants: Vec<EnumVariant>,
    native_branches: Vec<rils_builtins::SumBranch>,
}

impl BuiltinEnumDeclaration {
    pub fn named(name: &str) -> Option<&'static Self> {
        builtin_enum_declarations()
            .iter()
            .find(|decl| decl.name == name)
    }

    pub fn native_branch(&self, index: usize) -> Option<rils_builtins::SumBranch> {
        self.native_branches.get(index).copied()
    }
}

pub fn builtin_enum_declarations() -> &'static [BuiltinEnumDeclaration] {
    static DECLARATIONS: OnceLock<Vec<BuiltinEnumDeclaration>> = OnceLock::new();
    DECLARATIONS.get_or_init(|| {
        rils_builtins::BUILTINS
            .iter()
            .filter(|declaration| declaration.kind == rils_builtins::BuiltinKind::Enum)
            .map(|declaration| {
                let source = declaration
                    .source
                    .expect("runtime enum has generated source");
                let tokens = rils_syntax::lex(source).expect("generated enum declaration must lex");
                let program = rils_syntax::parser::parse_builtin_declarations(tokens)
                    .expect("generated enum declaration must parse");
                program
                    .statements
                    .into_iter()
                    .find_map(|statement| match statement {
                        crate::ast::Stmt::Enum {
                            name,
                            generic_parameters,
                            variants,
                            ..
                        } if name == declaration.path
                            || Some(name.as_str()) == declaration.path.rsplit("::").next() =>
                        {
                            Some(BuiltinEnumDeclaration {
                                native_branches: rils_builtins::SumBranch::bind_enum(
                                    declaration.path,
                                    &generic_parameters,
                                    &variants,
                                ),
                                name: declaration.path,
                                generic_parameters,
                                variants,
                            })
                        }
                        _ => None,
                    })
                    .expect("generated source contains its enum declaration")
            })
            .collect()
    })
}

pub fn builtin_struct_declarations() -> &'static [BuiltinStructDeclaration] {
    static DECLARATIONS: OnceLock<Vec<BuiltinStructDeclaration>> = OnceLock::new();
    DECLARATIONS.get_or_init(|| {
        rils_builtins::BUILTINS
            .iter()
            .filter(|declaration| {
                declaration.kind == rils_builtins::BuiltinKind::Struct
                    && declaration.structural_sequence.is_none()
            })
            .map(|declaration| BuiltinStructDeclaration {
                associated_types: associated_types(declaration).clone(),
                name: declaration.path,
                opaque_native: declaration.opaque_native,
                generic_parameters: declaration
                    .type_parameters
                    .iter()
                    .map(|name| GenericParameter {
                        is_const: false,
                        name: (*name).into(),
                        bounds: Vec::new(),
                        default: None,
                        span: Span::default(),
                    })
                    .collect(),
                fields: declaration
                    .members
                    .iter()
                    .filter(|member| member.kind == rils_builtins::BuiltinMemberKind::Field)
                    .map(|member| NamedField {
                        name: member.name.into(),
                        type_annotation: super::resolve_type_pattern(
                            member.value_type.expect("declared field type"),
                        ),
                        span: Span::default(),
                    })
                    .collect(),
            })
            .collect()
    })
}

/// Interpreter installation keeps host declarations in the capability registry;
/// layout checks and compilation consume the complete declaration set above.
pub fn builtin_runtime_struct_declarations() -> &'static [BuiltinStructDeclaration] {
    static DECLARATIONS: OnceLock<Vec<BuiltinStructDeclaration>> = OnceLock::new();
    DECLARATIONS.get_or_init(|| {
        builtin_struct_declarations()
            .iter()
            .filter(|item| is_runtime(item.name))
            .cloned()
            .collect()
    })
}

pub fn builtin_runtime_enum_declarations() -> &'static [BuiltinEnumDeclaration] {
    static DECLARATIONS: OnceLock<Vec<BuiltinEnumDeclaration>> = OnceLock::new();
    DECLARATIONS.get_or_init(|| {
        builtin_enum_declarations()
            .iter()
            .filter(|item| is_runtime(item.name))
            .cloned()
            .collect()
    })
}

fn is_runtime(name: &str) -> bool {
    rils_builtins::builtin(name)
        .is_some_and(|item| item.backend == rils_builtins::BuiltinBackend::Runtime)
}

pub(super) fn associated_types(
    declaration: &'static rils_builtins::BuiltinDeclaration,
) -> &'static HashMap<(String, String), crate::types::Type> {
    type AssociatedTypes = HashMap<(String, String), crate::types::Type>;
    static TYPES: OnceLock<HashMap<&'static str, AssociatedTypes>> = OnceLock::new();
    &TYPES.get_or_init(|| {
        rils_builtins::BUILTINS
            .iter()
            .map(|declaration| (declaration.path, parse_associated_types(declaration)))
            .collect()
    })[declaration.path]
}

fn parse_associated_types(
    declaration: &rils_builtins::BuiltinDeclaration,
) -> HashMap<(String, String), crate::types::Type> {
    let mut result = HashMap::new();
    if let Some(source) = declaration.source {
        let tokens = rils_syntax::lex(source).expect("generated declaration must lex");
        let program = rils_syntax::parser::parse_builtin_declarations(tokens)
            .expect("generated declaration must parse");
        for statement in program.statements {
            if let crate::ast::Stmt::Impl {
                trait_name: Some(trait_name),
                target,
                associated_types,
                ..
            } = statement
                && (matches!(&target, crate::types::Type::Named { name, .. } if name == declaration.path)
                    || declaration
                        .structural_sequence
                        .is_some_and(|mapping| mapping.argument(&target).is_some()))
            {
                for associated in associated_types {
                    if let Some(value) = associated.value {
                        result.insert((trait_name.clone(), associated.name), value);
                    }
                }
            }
        }
    }
    result
}
