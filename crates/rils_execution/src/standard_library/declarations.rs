//! Adapt declared standard-library records and enums to the shared execution type model.
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
};

use crate::{
    ast::{GenericParameter, NamedField, Stmt},
    source::Span,
    value::{EnumType, StructType},
};

pub(crate) fn context() -> crate::runtime_builtins::NativeOwnedContext {
    let mut context = crate::runtime_builtins::NativeOwnedContext::default();
    for declaration in rils_builtins::BUILTINS {
        let include = matches!(declaration.backend, rils_builtins::BuiltinBackend::Host(_))
            || (matches!(declaration.backend, rils_builtins::BuiltinBackend::Runtime)
                && declaration.kind == rils_builtins::BuiltinKind::Enum
                && declaration.type_parameters.is_empty()
                && declaration.source.is_some());
        if !include {
            continue;
        }
        let implemented_traits: HashSet<String> = declaration
            .trait_impls
            .iter()
            .filter(|implementation| implementation.requirements.is_empty())
            .map(|implementation| implementation.trait_name.to_owned())
            .collect();
        let generic_parameters = declaration
            .type_parameters
            .iter()
            .map(|name| GenericParameter {
                name: (*name).into(),
                is_const: false,
                bounds: Vec::new(),
                default: None,
                span: Span::default(),
            })
            .collect();
        match declaration.kind {
            rils_builtins::BuiltinKind::Struct => {
                let fields = declaration
                    .members
                    .iter()
                    .filter(|member| member.kind == rils_builtins::BuiltinMemberKind::Field)
                    .map(|member| NamedField {
                        name: member.name.into(),
                        type_annotation: rils_frontend::standard_library::resolve_type_pattern(
                            member.value_type.expect("declared field type"),
                        ),
                        span: Span::default(),
                    })
                    .collect();
                context.structs.push(Rc::new(StructType {
                    name: declaration.path.into(),
                    opaque_native: declaration.opaque_native,
                    generic_parameters,
                    fields,
                    field_indices: Default::default(),
                    methods: Default::default(),
                    trait_methods: Default::default(),
                    copy_policy: Default::default(),
                    implemented_traits: RefCell::new(implemented_traits),
                    trait_instances: Default::default(),
                    associated_types: RefCell::new(HashMap::new()),
                }));
            }
            rils_builtins::BuiltinKind::Enum => {
                let source = declaration.source.expect("declared enum source");
                let tokens = rils_frontend::lexer::lex(source).expect("generated enum lexes");
                let program = rils_frontend::parser::parse_builtin_declarations(tokens)
                    .expect("generated enum parses");
                let variants = program
                    .statements
                    .into_iter()
                    .find_map(|statement| match statement {
                        Stmt::Enum { variants, .. } => Some(variants),
                        _ => None,
                    })
                    .expect("generated enum has variants");
                context.enums.push(Rc::new(EnumType {
                    name: declaration.path.into(),
                    host_definition: None,
                    generic_parameters,
                    variants,
                    methods: Default::default(),
                    trait_methods: Default::default(),
                    copy_policy: Default::default(),
                    implemented_traits: RefCell::new(implemented_traits),
                    trait_instances: Default::default(),
                    associated_types: Default::default(),
                }));
            }
            _ => {}
        }
    }
    context
}
