use rils_builtins::{
    BuiltinKind, BuiltinMemberKind, ReceiverMode, TypePattern, builtin, native_definitions,
};
use rils_stdlib_macros::decl_rils_source;

#[test]
fn trait_impl_targets_locality_is_declared_by_the_standard_library() {
    let fundamental = rils_builtins::BUILTINS
        .iter()
        .filter(|declaration| declaration.fundamental)
        .map(|declaration| declaration.path)
        .collect::<Vec<_>>();
    assert_eq!(fundamental, vec!["Box"]);
    for name in ["Vec", "Option", "Rc"] {
        assert!(!builtin(name).unwrap().fundamental, "{name}");
    }
}

fn native(path: &str) -> &'static rils_builtins::BuiltinDeclaration {
    native_definitions::DECLARATIONS
        .iter()
        .find(|declaration| declaration.path == path)
        .expect("Rust definition is exported")
}

#[test]
fn every_collected_native_declaration_is_published_once() {
    for declaration in native_definitions::DECLARATIONS {
        let matching = rils_builtins::BUILTINS
            .iter()
            .filter(|item| item.path == declaration.path)
            .collect::<Vec<_>>();
        assert_eq!(matching.len(), 1, "{}", declaration.path);
        let published = matching[0];
        assert_eq!(published.kind, declaration.kind);
        assert_eq!(published.type_parameters, declaration.type_parameters);
        assert_eq!(published.members.len(), declaration.members.len());
    }
}

#[test]
fn ordinary_functions_have_module_paths_and_are_not_prelude_exports() {
    for name in rils_builtins::builtin_module_members("prelude") {
        assert!(
            rils_builtins::builtin_function(rils_builtins::resolve_builtin_import(name)).is_none(),
            "{name}"
        );
    }
    for function in rils_builtins::BUILTINS
        .iter()
        .filter(|item| item.kind == BuiltinKind::Function)
    {
        assert!(function.path.contains("::"), "{}", function.path);
        assert!(!rils_builtins::builtin_module_members("prelude").contains(&function.path));
    }
    for name in ["type_of", "clone", "is_some", "is_none", "is_ok", "is_err"] {
        assert!(rils_builtins::builtin_function(name).is_none());
    }
}

#[test]
fn basic_metadata_types_come_from_rust_definitions() {
    for (name, definition) in [
        ("Box", native("Box")),
        ("FormatError", native("FormatError")),
    ] {
        let published = builtin(name).expect("basic type is in the public catalog");
        assert_eq!(published.path, definition.path);
        assert_eq!(published.kind, BuiltinKind::Struct);
        assert_eq!(published.members.len(), definition.members.len());
    }
}

#[test]
fn io_error_metadata_comes_from_rust_definitions() {
    for (path, definition) in [
        ("std::io::Error", native("std::io::Error")),
        ("std::io::ErrorKind", native("std::io::ErrorKind")),
    ] {
        let published = builtin(path).expect("host IO error type is in the public catalog");
        assert_eq!(published.path, definition.path);
        assert_eq!(published.members.len(), definition.members.len());
        assert!(matches!(
            published.backend,
            rils_builtins::BuiltinBackend::Host("std::io")
        ));
    }
}

#[test]
fn shared_handle_methods_export_native_symbols_without_runtime_ids() {
    for (name, definition, methods) in [
        (
            "Rc",
            native("Rc"),
            &["new", "strong_count", "downgrade"][..],
        ),
        (
            "Weak",
            native("Weak"),
            &["upgrade", "strong_count", "weak_count"][..],
        ),
    ] {
        let published = builtin(name).expect("shared handle is in the public catalog");
        assert_eq!(published.path, definition.path);
        for method in methods {
            let member = published.member(method).expect("shared handle method");
            assert!(member.native_symbol.is_some(), "{name}::{method}");
        }
    }
}

#[test]
fn cell_methods_export_native_symbols_without_runtime_ids() {
    let published = builtin("Cell").expect("Cell is in the public catalog");
    assert_eq!(published.path, native("Cell").path);
    for method in ["new", "get", "set", "replace"] {
        let member = published.member(method).expect("Cell method");
        assert!(member.native_symbol.is_some());
    }
}

#[test]
fn rust_option_definition_matches_the_existing_public_catalog() {
    let generated = native("Option");
    let published = builtin("Option").expect("Option is in the public catalog");
    assert_eq!(generated.path, published.path);
    assert_eq!(generated.kind, BuiltinKind::Enum);
    assert_eq!(generated.type_parameters, published.type_parameters);
    assert_eq!(generated.documentation, "An optional value.");
    assert_eq!(generated.members.len(), published.members.len());

    for member in generated.members {
        let original = published
            .member(member.name)
            .expect("member exists in public catalog");
        assert_eq!(member.kind, original.kind);
        assert_eq!(member.value_type, original.value_type);
        assert_eq!(member.receiver, original.receiver);
        assert_eq!(member.documentation, original.documentation);
        if let (Some(left), Some(right)) = (member.signature, original.signature) {
            assert_eq!(left.parameters, right.parameters);
            assert_eq!(left.result, right.result);
        }
    }

    let is_some = generated.member("is_some").unwrap();
    assert!(generated.member("has_value").is_none());
    assert_eq!(is_some.kind, BuiltinMemberKind::Method);
    assert_eq!(is_some.receiver, Some(ReceiverMode::Shared));
    assert_eq!(is_some.native_symbol, Some("core::option::option::is_some"));
    assert_eq!(is_some.signature.unwrap().result, TypePattern::Bool);
    assert!(!is_some.native_bridge);
    for (owner, methods) in [
        (
            "Option",
            &[
                "unwrap",
                "unwrap_or",
                "expect",
                "take",
                "or",
                "xor",
                "replace",
            ][..],
        ),
        (
            "Result",
            &["unwrap", "unwrap_or", "expect", "unwrap_err", "expect_err"][..],
        ),
    ] {
        let declaration = builtin(owner).unwrap();
        for method in methods {
            let member = declaration.member(method).unwrap();
            assert!(member.native_bridge, "{owner}::{method}");
            assert!(member.native_symbol.is_some());
        }
    }
    assert_eq!(
        is_some.documentation,
        "Returns true when a value is present."
    );
}

#[test]
fn rust_range_definition_matches_the_public_catalog() {
    let generated = native("Range");
    let published = builtin("Range").expect("Range is in the public catalog");
    assert_eq!(generated.path, published.path);
    assert_eq!(generated.kind, BuiltinKind::Struct);
    assert_eq!(generated.type_parameters, &["T"]);
    assert_eq!(generated.documentation, "A half-open integer range.");
    let method = generated.member("next").expect("generated method");
    let public = published.member("next").expect("published method");
    assert_eq!(method.receiver, public.receiver);
    let generated_signature = method.signature.expect("generated signature");
    let public_signature = public.signature.expect("published signature");
    assert_eq!(generated_signature.parameters, public_signature.parameters);
    assert_eq!(generated_signature.result, public_signature.result);
}

#[test]
fn rust_vec_deque_definition_matches_the_public_catalog() {
    let generated = native("VecDeque");
    let published = builtin("VecDeque").expect("VecDeque is in the public catalog");
    assert_eq!(generated.kind, BuiltinKind::Struct);
    assert_eq!(generated.type_parameters, &["T"]);
    assert_eq!(generated.members.len(), published.members.len());
    for method in generated.members {
        let public = published.member(method.name).expect("published method");
        assert_eq!(method.kind, public.kind);
        assert_eq!(method.receiver, public.receiver);
        let generated_signature = method.signature.expect("generated signature");
        let public_signature = public.signature.expect("published signature");
        assert_eq!(generated_signature.parameters, public_signature.parameters);
        assert_eq!(generated_signature.result, public_signature.result);
    }
}

#[test]
fn rust_binary_heap_definition_matches_the_public_catalog() {
    let generated = native("BinaryHeap");
    let published = builtin("BinaryHeap").expect("BinaryHeap is in the public catalog");
    assert_eq!(generated.kind, BuiltinKind::Struct);
    assert_eq!(generated.type_parameters, &["T"]);
    assert_eq!(generated.members.len(), published.members.len());
    for method in generated.members {
        let public = published.member(method.name).expect("published method");
        assert_eq!(method.kind, public.kind);
        assert_eq!(method.receiver, public.receiver);
        assert_eq!(method.documentation, public.documentation);
        let generated_signature = method.signature.expect("generated signature");
        let public_signature = public.signature.expect("published signature");
        assert_eq!(generated_signature.parameters, public_signature.parameters);
        assert_eq!(generated_signature.result, public_signature.result);
    }
}

#[test]
fn rust_trait_definitions_supply_the_public_catalog() {
    let clone = builtin("Clone").expect("Clone is in the public catalog");
    let copy = builtin("Copy").expect("Copy is in the public catalog");
    assert_eq!(clone.kind, BuiltinKind::Trait);
    assert_eq!(copy.kind, BuiltinKind::Trait);
    assert_eq!(clone.documentation, "Explicit owned duplication.");
    assert_eq!(copy.documentation, "Values duplicated by ordinary reads.");
    assert_eq!(clone.members.len(), 1);
    assert!(copy.members.is_empty());
    assert!(clone.supertraits.is_empty());
    assert_eq!(copy.supertraits, &["Clone"]);
    let member = clone.member("clone").unwrap();
    assert_eq!(member.kind, BuiltinMemberKind::Method);
    assert_eq!(member.receiver, Some(ReceiverMode::Shared));
    assert_eq!(member.native_symbol, Some("Clone::clone"));
    assert_eq!(member.signature.unwrap().result, TypePattern::SelfType);
    assert_eq!(
        member.documentation,
        "Explicitly duplicates an owned value."
    );
    assert_eq!(native("Clone").path, clone.path);
    assert_eq!(native("Copy").path, copy.path);
}

#[test]
fn grouped_native_traits_match_the_public_catalog() {
    for (path, generated) in [
        ("Default", native("Default")),
        ("Eq", native("Eq")),
        ("Hash", native("Hash")),
        ("BitFlags", native("BitFlags")),
    ] {
        let published = builtin(path).expect("trait is in the public catalog");
        assert_eq!(generated.path, published.path);
        assert_eq!(generated.kind, published.kind);
        assert_eq!(generated.documentation, published.documentation);
        assert_eq!(generated.backend, published.backend);
        assert_eq!(generated.members.len(), published.members.len());
        for member in generated.members {
            let original = published
                .member(member.name)
                .expect("trait member is exported");
            assert_eq!(member.kind, original.kind);
            assert_eq!(member.receiver, original.receiver);
            match (member.signature, original.signature) {
                (Some(left), Some(right)) => {
                    assert_eq!(left.parameters, right.parameters);
                    assert_eq!(left.result, right.result);
                    assert_eq!(left.variadic, right.variadic);
                }
                (None, None) => {}
                _ => panic!("trait signature mismatch for {path}::{}", member.name),
            }
        }
    }
}

#[test]
fn rust_result_definition_matches_the_existing_public_catalog() {
    let generated = native("Result");
    let published = builtin("Result").expect("Result is in the public catalog");
    assert_eq!(generated.path, published.path);
    assert_eq!(generated.kind, BuiltinKind::Enum);
    assert_eq!(generated.type_parameters, published.type_parameters);
    assert_eq!(generated.documentation, published.documentation);
    assert_eq!(generated.members.len(), published.members.len());

    for member in generated.members {
        let original = published
            .member(member.name)
            .expect("member exists in public catalog");
        assert_eq!(member.kind, original.kind);
        assert_eq!(member.value_type, original.value_type);
        assert_eq!(member.receiver, original.receiver);
        assert_eq!(member.documentation, original.documentation);
        if let (Some(left), Some(right)) = (member.signature, original.signature) {
            assert_eq!(left.parameters, right.parameters);
            assert_eq!(left.result, right.result);
        }
    }
    for name in ["is_ok", "is_err", "ok", "err"] {
        assert!(generated.member(name).is_some());
    }
}

#[test]
fn integer_family_matches_the_existing_integer_api() {
    let generated = &native_definitions::integer::INTRINSICS;
    assert_eq!(generated.len(), rils_builtins::INTEGER_INTRINSICS.len());
    for method in *generated {
        let published = rils_builtins::intrinsic(method.symbol).unwrap();
        assert_eq!(method.name, published.name);
        assert_eq!(method.kind, published.kind);
        assert_eq!(method.signature.parameters, published.signature.parameters);
        assert_eq!(method.signature.result, published.signature.result);
        assert_eq!(method.documentation, published.documentation);
    }
    let source = rils_stdlib::integer_definition!(decl_rils_source);
    assert!(source.contains("impl i32"));
    assert!(!source.contains("struct Number"));
    let tokens = rils_syntax::lex(source).unwrap();
    let program = rils_syntax::parser::parse_builtin_declarations(tokens).unwrap();
    assert_eq!(
        program
            .statements
            .iter()
            .filter(|statement| matches!(
                statement,
                rils_syntax::ast::Stmt::Impl {
                    trait_name: None,
                    ..
                }
            ))
            .count(),
        12
    );
    assert_eq!(
        program
            .statements
            .iter()
            .filter(|statement| matches!(statement,
                rils_syntax::ast::Stmt::Impl { trait_name: Some(name), .. } if name == "Default"
            ))
            .count(),
        12
    );
    assert!(
        program
            .statements
            .iter()
            .all(|statement| matches!(statement, rils_syntax::ast::Stmt::Impl { .. }))
    );
}

#[test]
fn float_family_and_string_match_the_public_catalog() {
    assert_eq!(
        native_definitions::float::INTRINSICS.len(),
        rils_builtins::FLOAT_INTRINSICS.len()
    );
    for method in native_definitions::float::INTRINSICS {
        let published = rils_builtins::intrinsic(method.symbol).unwrap();
        assert_eq!(method.name, published.name);
        assert_eq!(method.kind, published.kind);
        assert_eq!(method.signature.parameters, published.signature.parameters);
        assert_eq!(method.signature.result, published.signature.result);
    }
    let string = builtin("string").expect("string is in the public catalog");
    let native = native("string");
    assert_eq!(string.kind, BuiltinKind::Primitive);
    assert_eq!(string.documentation, native.documentation);
    assert_eq!(string.members.len(), native.members.len());
    for member in native.members {
        let published = string.member(member.name).unwrap();
        assert_eq!(member.receiver, published.receiver);
        assert_eq!(
            member.signature.unwrap().parameters,
            published.signature.unwrap().parameters
        );
        assert_eq!(
            member.signature.unwrap().result,
            published.signature.unwrap().result
        );
    }
}
