use rils_compiler::{compile, hir::HirTypeDefinition};
use rils_frontend::ast::EnumVariant;

#[test]
fn compiler_preserves_all_declared_enum_variants_in_order() {
    let program = compile("").unwrap();
    for declaration in rils_builtins::BUILTINS
        .iter()
        .filter(|item| item.kind == rils_builtins::BuiltinKind::Enum)
    {
        let definitions = program
            .types
            .iter()
            .filter_map(|item| match item {
                HirTypeDefinition::Enum { name, variants, .. } if name == declaration.path => {
                    Some(variants)
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(definitions.len(), 1, "{}", declaration.path);
        assert_eq!(
            definitions[0]
                .iter()
                .map(|variant| match variant {
                    EnumVariant::Unit { name, .. }
                    | EnumVariant::Tuple { name, .. }
                    | EnumVariant::Record { name, .. } => name.as_str(),
                })
                .collect::<Vec<_>>(),
            declaration
                .members
                .iter()
                .filter(|member| member.kind == rils_builtins::BuiltinMemberKind::Variant)
                .map(|member| member.name)
                .collect::<Vec<_>>(),
            "{}",
            declaration.path
        );
    }
}

#[test]
fn compiler_preserves_all_declared_structs_once_including_host_capability_records() {
    let program = compile("").unwrap();
    for declaration in rils_builtins::BUILTINS
        .iter()
        .filter(|item| item.kind == rils_builtins::BuiltinKind::Struct)
    {
        let definitions = program
            .types
            .iter()
            .filter_map(|item| match item {
                HirTypeDefinition::Struct {
                    name,
                    opaque_native,
                    generic_parameters,
                    fields,
                } if name == declaration.path => Some((opaque_native, generic_parameters, fields)),
                _ => None,
            })
            .collect::<Vec<_>>();
        if declaration.structural_sequence.is_some() {
            assert!(
                definitions.is_empty(),
                "{} must not create a nominal type",
                declaration.path
            );
            continue;
        }
        assert_eq!(definitions.len(), 1, "{}", declaration.path);
        let (opaque, parameters, fields) = definitions[0];
        assert_eq!(*opaque, declaration.opaque_native);
        assert_eq!(
            parameters
                .iter()
                .map(|p| p.name.as_str())
                .collect::<Vec<_>>(),
            declaration.type_parameters
        );
        assert_eq!(
            fields.len(),
            declaration
                .members
                .iter()
                .filter(|m| m.kind == rils_builtins::BuiltinMemberKind::Field)
                .count()
        );
        for (field, member) in fields.iter().zip(
            declaration
                .members
                .iter()
                .filter(|member| member.kind == rils_builtins::BuiltinMemberKind::Field),
        ) {
            assert_eq!(field.name, member.name);
            assert_eq!(
                field.type_annotation,
                rils_frontend::standard_library::resolve_type_pattern(member.value_type.unwrap())
            );
        }
    }
}
