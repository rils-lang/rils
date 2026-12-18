use rils_builtins::{
    BUILTIN_MODULES, BUILTINS, BuiltinBackend, BuiltinKind, BuiltinMemberKind, FLOAT_INTRINSICS,
    INTEGER_INTRINSICS, IntrinsicKind, TypePattern, builtin, builtin_member,
    builtin_module_members, native_member,
};
use rils_stdlib_macros::decl_rils_source;

#[test]
fn context_entries_supply_macro_policies_signatures_and_capabilities() {
    let mut names = std::collections::HashSet::new();
    for definition in rils_builtins::STANDARD_NATIVE_MACROS {
        assert!(names.insert(definition.name));
        let declaration = rils_builtins::macro_declaration(definition.name).unwrap();
        let entry = declaration.entry.unwrap();
        assert_eq!(entry.macro_definition, Some(*definition));
        assert!(
            !entry.macro_signatures.is_empty(),
            "built-in macro `{}` must declare editor signature help metadata",
            definition.name
        );
        assert!(
            !declaration.documentation.is_empty(),
            "built-in macro `{}` must declare documentation",
            definition.name
        );
        assert_eq!(
            (entry.min_arity, entry.max_arity),
            (definition.min_arity, definition.max_arity)
        );
        assert_eq!(entry.format, definition.format);
        if definition.kind == rils_syntax::macros::BuiltinMacroKind::Forward {
            assert!(std::ptr::eq(
                rils_builtins::macro_function(definition.target).unwrap(),
                declaration
            ));
            assert_eq!(declaration.kind, BuiltinKind::Function);
            assert!(declaration.signature.is_some());
            if entry.output {
                assert!(matches!(declaration.backend, BuiltinBackend::Host(_)));
                assert!(
                    declaration.native_symbol.is_none(),
                    "output cannot bypass capability linking"
                );
            } else {
                assert_eq!(declaration.backend, BuiltinBackend::Runtime);
            }
        } else {
            assert!(definition.target.is_empty());
            assert!(rils_builtins::macro_function(definition.target).is_none());
            assert_eq!(declaration.kind, BuiltinKind::Macro);
            assert!(declaration.signature.is_none());
            assert_eq!(declaration.backend, BuiltinBackend::Metadata);
            assert!(!entry.output);
        }
    }
    assert_eq!(
        names,
        std::collections::HashSet::from([
            "print",
            "println",
            "eprint",
            "eprintln",
            "assert",
            "assert_eq",
            "assert_ne",
            "format",
            "matches",
            "vec",
        ])
    );
    for method in ["ln", "log2", "log10", "exp", "exp2", "powf", "powi"] {
        assert!(
            FLOAT_INTRINSICS.iter().any(|entry| entry.name == method),
            "missing float intrinsic {method}"
        );
    }
    assert!(rils_builtins::builtin_function("type_of").is_none());
}

#[test]
fn catalog_lookups_preserve_static_declaration_identity() {
    for declaration in BUILTINS {
        assert!(std::ptr::eq(
            builtin(declaration.path).unwrap(),
            declaration
        ));
        for member in declaration.members {
            assert!(std::ptr::eq(
                builtin_member(declaration.path, member.name).unwrap(),
                member,
            ));
        }
    }
}

#[test]
fn owned_native_bridge_exports_a_symbol_without_legacy_id() {
    let constructor = builtin_member("Rc", "new").expect("Rc::new is declared");
    let symbol = constructor.native_symbol.expect("native symbol");
    assert!(std::ptr::eq(native_member(symbol).unwrap(), constructor));
}

#[test]
fn exported_trait_methods_keep_their_trait_identity() {
    let into_iter = builtin_member("Vec", "into_iter").expect("Vec iterator implementation");
    assert_eq!(into_iter.trait_name, Some("IntoIterator"));
    let next = builtin_member("Iter", "next").expect("Iter iterator implementation");
    assert_eq!(next.trait_name, Some("Iterator"));
    let inherent = builtin_member("Vec", "len").expect("Vec inherent method");
    assert_eq!(inherent.trait_name, None);
}

#[test]
fn module_tree_and_catalog_have_no_legacy_stdlib_directory() {
    assert!(
        !std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("stdlib")
            .exists(),
        "legacy crates/rils_builtins/stdlib directory should be removed"
    );
    let mut seen_paths = std::collections::HashSet::new();
    for module in BUILTIN_MODULES {
        assert!(
            seen_paths.insert(module.path),
            "duplicate module path `{}`",
            module.path
        );
    }
    assert!(BUILTIN_MODULES.iter().any(|module| {
        module.path == "std::collections"
            && module.members
                == [
                    "BTreeMap",
                    "BTreeSet",
                    "BinaryHeap",
                    "HashMap",
                    "HashSet",
                    "Vec",
                    "VecDeque",
                ]
    }));
    for root_module in ["core", "std", "prelude"] {
        let decl = builtin(root_module).expect("root built-in module declaration");
        assert_eq!(decl.kind, BuiltinKind::Module);
        assert_eq!(decl.backend, BuiltinBackend::Metadata);
    }
}

#[test]
fn collection_constructors_use_native_symbols() {
    for (owner, method) in [("Vec", "new"), ("HashMap", "new"), ("HashSet", "new")] {
        let member = builtin_member(owner, method).expect("collection constructor");
        assert!(member.native_symbol.is_some(), "{owner}::{method}");
    }
}

#[test]
fn native_symbols_are_unique_and_resolve_to_their_declarations() {
    let vec_push = builtin_member("Vec", "push").expect("Vec::push is exported");
    assert_eq!(vec_push.native_symbol, Some("core::collections::vec::push"));
    let queue_push =
        builtin_member("VecDeque", "push_back").expect("VecDeque::push_back is exported");
    assert_eq!(
        queue_push.native_symbol,
        Some("core::collections::vec_deque::push_back")
    );
    let heap_push = builtin_member("BinaryHeap", "push").expect("BinaryHeap::push is exported");
    assert_eq!(
        heap_push.native_symbol,
        Some("core::collections::binary_heap::push")
    );
    let mut symbols = std::collections::HashSet::new();
    for declaration in BUILTINS {
        for member in declaration.members {
            if let Some(symbol) = member.native_symbol {
                assert!(symbols.insert(symbol), "duplicate native symbol `{symbol}`");
                assert!(symbol.ends_with(&format!("::{}", member.name)));
                assert!(member.signature.is_some());
                assert_eq!(
                    rils_builtins::native_member(symbol).unwrap().name,
                    member.name
                );
            }
        }
    }
    assert!(!symbols.is_empty());
}

use rils_syntax::{FloatType, IntegerType, Type, ast::Stmt, lex, parse};

#[test]
fn type_pattern_macro_resolves_nested_types_without_manual_construction() {
    const PATTERN: TypePattern = rils_builtins::type_pattern!(Result<Vec<string>, std::io::Error>);

    assert_eq!(
        PATTERN,
        TypePattern::Result {
            ok: &TypePattern::Named {
                path: "Vec",
                arguments: &[TypePattern::String],
            },
            error: &TypePattern::Named {
                path: "std::io::Error",
                arguments: &[],
            },
        }
    );
}

#[test]
fn declarations_have_unique_stable_identity_and_complete_metadata() {
    let intrinsics = INTEGER_INTRINSICS
        .iter()
        .chain(FLOAT_INTRINSICS)
        .collect::<Vec<_>>();
    for (index, left) in intrinsics.iter().enumerate() {
        assert!(
            intrinsics[index + 1..]
                .iter()
                .all(|right| left.symbol != right.symbol)
        );
    }
    for declarations in [INTEGER_INTRINSICS, FLOAT_INTRINSICS] {
        for (index, left) in declarations.iter().enumerate() {
            assert!(
                declarations[index + 1..]
                    .iter()
                    .all(|right| left.kind != right.kind || left.name != right.name)
            );
        }
    }
    for (index, declaration) in BUILTINS.iter().enumerate() {
        assert!(
            BUILTINS[index + 1..]
                .iter()
                .all(|other| declaration.path != other.path)
        );
        assert!(
            !declaration.documentation.is_empty(),
            "{} requires documentation",
            declaration.path
        );
        for (member_index, member) in declaration.members.iter().enumerate() {
            assert!(
                !member.documentation.is_empty(),
                "{}::{} requires documentation",
                declaration.path,
                member.name
            );
            assert!(
                declaration.members[member_index + 1..]
                    .iter()
                    .all(|other| member.name != other.name)
            );
            if member.kind == BuiltinMemberKind::Method {
                assert!(member.signature.is_some());
                assert!(member.receiver.is_some());
            }
        }
    }
}

#[test]
fn exported_option_result_callbacks_use_native_symbols() {
    for (type_name, methods) in [
        ("Option", &["map", "and_then", "or_else", "filter"][..]),
        ("Result", &["map", "map_err", "and_then", "or_else"][..]),
    ] {
        let declaration = builtin(type_name).expect("declared standard type");
        for method in methods {
            let member = declaration
                .member(method)
                .expect("exported callback method");
            assert!(member.native_symbol.is_some(), "{type_name}::{method}");
            assert_eq!(
                member.signature.unwrap().parameter_capabilities,
                &[(0, rils_builtins::CallableTraitKind::Once)]
            );
            assert!(member.documentation.contains("core::ops::FnOnce"));
        }
    }
}

#[test]
fn collection_constructors_export_native_symbols_without_ids() {
    for owner in ["VecDeque", "BinaryHeap", "BTreeMap", "BTreeSet"] {
        let constructor = builtin_member(owner, "new").expect("constructor");
        let symbol = constructor.native_symbol.expect("native symbol");
        assert!(std::ptr::eq(native_member(symbol).unwrap(), constructor));
    }
}

#[test]
fn queue_and_heap_members_use_native_symbols_without_ids() {
    for owner in ["VecDeque", "BinaryHeap"] {
        let declaration = builtin(owner).expect("collection declaration");
        for member in declaration.members {
            let symbol = member.native_symbol.expect("native symbol");
            assert!(std::ptr::eq(native_member(symbol).unwrap(), member));
        }
    }
}

#[test]
fn map_and_set_size_methods_use_native_symbols_without_ids() {
    for owner in ["HashMap", "BTreeMap", "HashSet", "BTreeSet"] {
        let declaration = builtin(owner).expect("collection declaration");
        for name in ["len", "is_empty"] {
            let member = declaration.member(name).expect("size method");
            assert!(!member.native_bridge, "{owner}::{name}");
            let symbol = member.native_symbol.expect("native symbol");
            assert!(std::ptr::eq(native_member(symbol).unwrap(), member));
        }
    }
}

#[test]
fn map_and_set_methods_use_native_symbols_without_ids() {
    for owner in ["HashMap", "BTreeMap", "HashSet", "BTreeSet"] {
        for member in builtin(owner).expect("collection declaration").members {
            if let Some(symbol) = member.native_symbol {
                assert!(std::ptr::eq(native_member(symbol).unwrap(), member));
            }
        }
    }
}

#[test]
fn migrated_hash_constructors_export_native_symbols_and_iterators() {
    for name in ["HashMap", "HashSet"] {
        let declaration = builtin(name).expect("migrated hash collection");
        let new = declaration.member("new").expect("constructor");
        assert!(std::ptr::eq(
            native_member(new.native_symbol.unwrap()).unwrap(),
            new
        ));
        let iter = declaration.member("iter").unwrap();
        assert!(std::ptr::eq(
            native_member(iter.native_symbol.unwrap()).unwrap(),
            iter
        ));
    }
}

#[test]
fn migrated_vec_exports_sequence_methods_without_legacy_ids() {
    let vector = builtin("Vec").expect("native Vec declaration");
    for name in [
        "new",
        "len",
        "is_empty",
        "push",
        "pop",
        "clear",
        "truncate",
        "insert",
        "remove",
        "swap_remove",
        "into_iter",
    ] {
        let member = vector.member(name).unwrap();
        assert!(member.native_symbol.is_some(), "Vec::{name}");
    }
    // `Vec::from` and `Vec::extend` are now provided through `From` and `Extend` traits.
    assert!(vector.member("from").is_none());
    assert!(vector.member("extend").is_none());
    assert!(
        rils_builtins::BUILTIN_IMPLS.iter().any(|implementation| {
            implementation.module == "core::convert"
                && implementation
                    .id
                    .contains("From<[T;N]>forcore::collections::Vec<T>")
        }),
        "BUILTIN_IMPLS: {:?}",
        rils_builtins::BUILTIN_IMPLS
            .iter()
            .map(|i| (i.module, i.id))
            .collect::<Vec<_>>()
    );
    assert!(rils_builtins::BUILTIN_IMPLS.iter().any(|implementation| {
        implementation.module == "core::iter"
            && implementation
                .id
                .contains("Extend<T>forcore::collections::Vec<T>")
    }));
}

#[test]
fn convert_and_collect_traits_and_numeric_matrices_are_published() {
    assert_eq!(
        builtin_module_members("core::convert"),
        &["From", "Into", "TryFrom", "TryInto"]
    );
    for trait_name in [
        "From",
        "Into",
        "TryFrom",
        "TryInto",
        "FromIterator",
        "Extend",
    ] {
        let decl = builtin(trait_name).expect("conversion/collection trait must exist");
        assert_eq!(decl.kind, BuiltinKind::Trait);
        assert!(
            builtin_module_members("prelude").contains(&trait_name),
            "`{trait_name}` must be re-exported by prelude"
        );
    }
    let iterator = builtin("Iterator").expect("Iterator trait");
    let collect = iterator.member("collect").expect("Iterator::collect");
    assert!(!collect.required);
    assert!(!collect.native_bridge);
    assert_eq!(collect.type_parameters, &["B"]);

    assert!(rils_builtins::numeric_from_supported(
        &rils_syntax::Type::Integer(IntegerType::I64),
        &rils_syntax::Type::Integer(IntegerType::I32)
    ));
    assert!(!rils_builtins::numeric_from_supported(
        &rils_syntax::Type::Integer(IntegerType::I32),
        &rils_syntax::Type::Integer(IntegerType::I64)
    ));
    assert_eq!(
        rils_builtins::numeric_try_from_error(
            &rils_syntax::Type::Integer(IntegerType::I16),
            &rils_syntax::Type::Integer(IntegerType::Usize)
        ),
        Some("TryFromIntError")
    );
    assert_eq!(
        rils_builtins::numeric_try_from_error(
            &rils_syntax::Type::Integer(IntegerType::I32),
            &rils_syntax::Type::Float(rils_syntax::FloatType::F64)
        ),
        Some("TryFromFloatError")
    );
}

#[test]
fn exported_trait_impl_methods_keep_public_names_and_range_next_is_native() {
    let range = builtin("Range").unwrap();
    let next = range.member("next").unwrap();
    assert!(next.native_symbol.is_some());
    assert!(rils_builtins::BUILTIN_IMPLS.iter().any(|implementation| {
        implementation.module == "core::iter"
            && implementation.source.contains("IntoIterator for I")
    }));

    let borrowed = builtin("Iter").unwrap();
    assert!(borrowed.member("next").is_some());
}

#[test]
fn source_implementations_preserve_their_complete_language_contract() {
    use rils_syntax::{
        ast::{Expr, Stmt},
        types::Type,
    };

    let mut identities = std::collections::HashSet::new();
    let mut found_iterator = false;
    for implementation in rils_builtins::BUILTIN_IMPLS {
        assert!(identities.insert(implementation.id));
        assert!(implementation.id.starts_with(implementation.module));
        let source = rils_syntax::parser::parse_builtin_declarations(
            rils_syntax::lex(implementation.source).unwrap(),
        )
        .unwrap();
        let [
            Stmt::Impl {
                generic_parameters,
                trait_name,
                target,
                associated_types,
                methods,
                ..
            },
        ] = source.statements.as_slice()
        else {
            panic!("one complete impl per declaration")
        };
        if implementation.module == "core::iter" && trait_name.as_deref() == Some("IntoIterator") {
            found_iterator = true;
            assert_eq!(generic_parameters.len(), 1);
            assert_eq!(generic_parameters[0].name, "I");
            assert_eq!(generic_parameters[0].bounds, [Type::named("Iterator")]);
            assert!(matches!(target, Type::Variable(name) if name == "I"));
            assert_eq!(associated_types.len(), 2);
            assert_eq!(methods.len(), 1);
            assert_eq!(methods[0].name, "into_iter");
            assert!(matches!(methods[0].body.statements.as_slice(),
                [Stmt::Expr { expression: Expr::Variable { name, .. }, terminated: false }]
                    if name == "self"));
        }
    }
    assert!(found_iterator);
}

#[test]
fn migrated_ref_cell_exposes_lexical_reference_signatures() {
    let cell = builtin("RefCell").expect("native RefCell declaration");
    for (name, mutable) in [("borrow", false), ("borrow_mut", true)] {
        let method = cell.member(name).expect("borrow method");
        let symbol = method.native_symbol.expect("native method symbol");
        let (owner, resolved) = rils_builtins::native_member_owner(symbol).unwrap();
        assert_eq!(owner.path, cell.path);
        assert!(std::ptr::eq(resolved, method));
        assert_eq!(
            method.signature.unwrap().result,
            TypePattern::Reference {
                mutable,
                inner: &TypePattern::Generic("T")
            }
        );
    }
}

#[test]
fn filesystem_functions_come_from_native_declarations() {
    for name in [
        "read_to_string",
        "write",
        "append",
        "try_exists",
        "create_dir_all",
        "remove_file",
        "remove_dir",
        "read_dir",
    ] {
        let path = format!("std::fs::{name}");
        let function = builtin(&path).expect("native filesystem declaration");
        assert_eq!(function.kind, BuiltinKind::Function);
        assert_eq!(function.backend, BuiltinBackend::Host("std::fs"));
        assert!(builtin_module_members("std::fs").contains(&name));
    }
}

#[test]
fn string_methods_export_native_symbols() {
    for member in builtin("string").unwrap().members {
        assert!(member.native_symbol.is_some(), "string::{}", member.name);
    }
}

#[test]
fn direct_option_result_methods_export_native_symbols() {
    for (type_name, methods) in [
        ("Option", &["is_some", "is_none"][..]),
        ("Result", &["is_ok", "is_err", "ok", "err"][..]),
    ] {
        let declaration = builtin(type_name).unwrap();
        for &name in methods {
            let member = declaration.member(name).unwrap();
            assert!(member.native_symbol.is_some(), "{type_name}::{name}");
        }
    }
}

#[test]
fn ordinary_functions_do_not_duplicate_methods() {
    for function in BUILTINS
        .iter()
        .filter(|item| item.kind == BuiltinKind::Function)
    {
        assert!(
            function
                .native_symbol
                .is_none_or(|symbol| native_member(symbol).is_none()),
            "{}",
            function.path
        );
    }
}

#[test]
fn runtime_members_have_a_native_symbol() {
    for declaration in BUILTINS {
        if declaration.backend != rils_builtins::BuiltinBackend::Runtime {
            continue;
        }
        for member in declaration.members {
            if matches!(
                member.kind,
                BuiltinMemberKind::Method | BuiltinMemberKind::AssociatedFunction
            ) {
                assert!(
                    member.native_symbol.is_some()
                        || (declaration.kind == BuiltinKind::Trait
                            && !member.required
                            && declaration.source.is_some()),
                    "{}::{} has no runtime binding",
                    declaration.path,
                    member.name
                );
            }
        }
    }
}

#[test]
fn numeric_intrinsics_use_their_declared_symbols() {
    for declaration in INTEGER_INTRINSICS {
        assert_eq!(
            declaration.symbol,
            format!("core::integer::{}", declaration.name)
        );
    }
    for declaration in FLOAT_INTRINSICS {
        assert_eq!(
            declaration.symbol,
            format!("core::float::{}", declaration.name)
        );
    }
}

#[test]
fn default_trait_has_a_catalog_defined_associated_function() {
    let declaration = builtin("Default").expect("Default trait declaration");
    assert_eq!(declaration.kind, BuiltinKind::Trait);
    let member = builtin_member("Default", "default").expect("Default::default declaration");
    assert_eq!(member.kind, BuiltinMemberKind::AssociatedFunction);
    let signature = member.signature.expect("Default::default signature");
    assert!(signature.parameters.is_empty());
    assert_eq!(signature.result, TypePattern::SelfType);
}

#[test]
fn rils_standard_library_files_supply_type_member_and_variant_metadata() {
    let option = builtin("Option").expect("Option declaration");
    assert_eq!(option.documentation, "An optional value.");
    assert_eq!(option.type_parameters, &["T"]);
    assert_eq!(
        option.member("None").expect("None variant").documentation,
        "An absent optional value."
    );
    assert_eq!(
        option.member("map").expect("Option::map").documentation,
        "Maps a present value with the supplied function.\nCallback `transform` requires `core::ops::FnOnce`."
    );

    let result = builtin("Result").expect("Result declaration");
    assert_eq!(result.type_parameters, &["T", "E"]);
    assert_eq!(
        result.member("Err").expect("Err variant").value_type,
        Some(TypePattern::Generic("E"))
    );

    let string = builtin("string").expect("string declaration");
    assert_eq!(string.kind, BuiltinKind::Primitive);
    assert_eq!(string.documentation, "An owned, growable UTF-8 string.");
    assert_eq!(
        string
            .member("push_str")
            .expect("string::push_str")
            .native_symbol,
        Some("core::string::string::push_str")
    );
    let str_slice = builtin("str").expect("str declaration");
    assert_eq!(str_slice.kind, BuiltinKind::Primitive);
    assert_eq!(
        str_slice.member("split").expect("str::split").native_symbol,
        Some("core::str::str::split")
    );
    assert_eq!(
        str_slice
            .member("split")
            .expect("str::split")
            .signature
            .expect("split signature")
            .result,
        TypePattern::Named {
            path: "Iter",
            arguments: &[TypePattern::Reference {
                mutable: false,
                inner: &TypePattern::Str,
            }],
        }
    );

    let vec = builtin("Vec").expect("Vec declaration");
    assert_eq!(vec.kind, BuiltinKind::Struct);
    assert_eq!(vec.type_parameters, &["T"]);
    assert_eq!(
        vec.member("new").expect("Vec::new").kind,
        BuiltinMemberKind::AssociatedFunction
    );

    let map = builtin("HashMap").expect("HashMap declaration");
    assert_eq!(map.type_parameters, &["K", "V"]);
    let insert = map.member("insert").expect("HashMap::insert");
    assert!(insert.native_symbol.is_some());

    let set = builtin("HashSet").expect("HashSet declaration");
    assert_eq!(set.type_parameters, &["T"]);
    let union = set.member("union").expect("HashSet::union");
    assert!(union.native_symbol.is_some());
}

#[test]
fn rils_standard_library_files_supply_traits_modules_and_free_functions() {
    let iterator = builtin("Iterator").expect("Iterator declaration");
    assert_eq!(iterator.kind, BuiltinKind::Trait);
    assert_eq!(iterator.documentation, "A stateful sequence producer.");
    assert_eq!(
        iterator.member("Item").expect("Iterator::Item").kind,
        BuiltinMemberKind::AssociatedType
    );
    let map = iterator.member("map").expect("Iterator::map");
    assert_eq!(map.type_parameters, &["U", "F"]);
    assert!(!map.required);
    assert!(map.native_bridge);
    assert_eq!(map.native_symbol, Some("Iterator::map"));
    for adapter in ["take", "skip", "enumerate", "map", "filter", "filter_map"] {
        let member = iterator
            .member(adapter)
            .unwrap_or_else(|| panic!("Iterator::{adapter} should be declared"));
        assert!(!member.required, "Iterator::{adapter} should be optional");
        assert!(
            member.native_bridge,
            "Iterator::{adapter} should use native bridge"
        );
        assert_eq!(
            member.native_symbol,
            Some(format!("Iterator::{adapter}").as_str())
        );
    }
    let source = iterator.source.expect("Iterator exports its source");
    let program =
        rils_syntax::parser::parse_builtin_declarations(rils_syntax::lex(source).unwrap())
            .expect("Iterator source parses");
    let methods = program
        .statements
        .into_iter()
        .find_map(|statement| match statement {
            rils_syntax::ast::Stmt::Trait { methods, .. } => Some(methods),
            _ => None,
        })
        .expect("Iterator trait is present");
    assert!(
        methods
            .iter()
            .find(|method| method.name == "map")
            .unwrap()
            .body
            .is_none()
    );
    assert!(
        methods
            .iter()
            .find(|method| method.name == "fold")
            .unwrap()
            .body
            .is_some()
    );
    assert_eq!(
        iterator.member("next").unwrap().receiver,
        Some(rils_builtins::ReceiverMode::Mutable)
    );

    let into_iterator = builtin("IntoIterator").expect("conversion trait");
    assert_eq!(
        into_iterator.member("Item").unwrap().kind,
        BuiltinMemberKind::AssociatedType
    );
    assert_eq!(
        into_iterator.member("IntoIter").unwrap().kind,
        BuiltinMemberKind::AssociatedType
    );

    let borrowed = builtin("Iter").expect("borrowed indexed iterator declaration");
    assert_eq!(borrowed.type_parameters, &["T"]);
    assert!(borrowed.member("next").unwrap().native_symbol.is_some());
    assert_eq!(
        borrowed.member("next").unwrap().signature.unwrap().result,
        TypePattern::Option(&TypePattern::Generic("T"))
    );

    for owner in ["HashMap", "BTreeMap", "HashSet", "BTreeSet"] {
        let declaration = builtin(owner).expect("map or set declaration");
        let iter = declaration
            .member("iter")
            .expect("borrowed iteration method");
        assert!(std::ptr::eq(
            native_member(iter.native_symbol.unwrap()).unwrap(),
            iter
        ));
        let into_iter = declaration
            .member("into_iter")
            .expect("owned iteration method");
        assert!(std::ptr::eq(
            native_member(into_iter.native_symbol.unwrap()).unwrap(),
            into_iter
        ));
    }

    assert!(builtin("Array").is_none());

    assert_eq!(
        builtin("core").expect("core module").documentation,
        "Host-independent core APIs."
    );
    let println = builtin("std::io::println").expect("std::io::println");
    assert!(println.signature.expect("println signature").variadic);
    assert_eq!(
        println.backend,
        rils_builtins::BuiltinBackend::Host("std::io")
    );
    assert!(builtin_module_members("std::io").contains(&"write_line"));
    assert_eq!(
        builtin("std::io::write")
            .expect("native std::io::write")
            .signature
            .expect("write signature")
            .parameters,
        &[TypePattern::BoundGeneric {
            name: "T",
            bounds: &[TypePattern::Named {
                path: "core::fmt::Display",
                arguments: &[]
            }]
        }]
    );
    let (option, some) = rils_builtins::builtin_variant("Some").unwrap();
    assert_eq!(option.path, "Option");
    assert_eq!(option.type_parameters, &["T"]);
    assert_eq!(some.kind, BuiltinMemberKind::Variant);
    assert!(some.signature.is_none());

    let formatter = builtin("Formatter").expect("Formatter declaration");
    for name in ["write_str", "write_derived_debug"] {
        let member = formatter.member(name).expect("Formatter member");
        let symbol = member.native_symbol.expect("Formatter native symbol");
        assert!(std::ptr::eq(native_member(symbol).unwrap(), member));
    }
    let write_derived_debug = formatter
        .member("write_derived_debug")
        .expect("Formatter::write_derived_debug");
    assert_eq!(
        write_derived_debug.receiver,
        Some(rils_builtins::ReceiverMode::Mutable)
    );
    assert_eq!(
        write_derived_debug
            .signature
            .expect("write_derived_debug signature")
            .parameters,
        &[TypePattern::Reference {
            mutable: false,
            inner: &TypePattern::BoundGeneric {
                name: "T",
                bounds: &[TypePattern::Named {
                    path: "core::fmt::Debug",
                    arguments: &[]
                }]
            },
        }]
    );
}

#[test]
fn rils_numeric_files_supply_intrinsics_constants_and_docs() {
    let try_from = INTEGER_INTRINSICS
        .iter()
        .find(|declaration| declaration.name == "try_from")
        .expect("integer try_from declaration");
    assert_eq!(try_from.kind, IntrinsicKind::AssociatedFunction);
    assert_eq!(try_from.signature.parameters, &[TypePattern::AnyInteger]);
    assert_eq!(
        try_from.documentation,
        "Converts an integer when its value is representable by the target type."
    );
    assert_eq!(
        try_from.signature.result,
        TypePattern::Result {
            ok: &TypePattern::SelfType,
            error: &TypePattern::Named {
                path: "TryFromIntError",
                arguments: &[],
            },
        }
    );

    let try_from_f32 = INTEGER_INTRINSICS
        .iter()
        .find(|declaration| declaration.name == "try_from_f32")
        .expect("integer try_from_f32 declaration");
    assert_eq!(try_from_f32.kind, IntrinsicKind::AssociatedFunction);
    assert_eq!(try_from_f32.signature.parameters, &[TypePattern::F32]);
    assert_eq!(
        try_from_f32.signature.result,
        TypePattern::Result {
            ok: &TypePattern::SelfType,
            error: &TypePattern::Named {
                path: "TryFromFloatError",
                arguments: &[],
            },
        }
    );

    let try_from_f64 = INTEGER_INTRINSICS
        .iter()
        .find(|declaration| declaration.name == "try_from_f64")
        .expect("integer try_from_f64 declaration");
    assert_eq!(try_from_f64.kind, IntrinsicKind::AssociatedFunction);
    assert_eq!(try_from_f64.signature.parameters, &[TypePattern::F64]);

    assert_eq!(
        builtin_module_members("core::num"),
        &[
            "ParseFloatError",
            "ParseIntError",
            "TryFromFloatError",
            "TryFromIntError"
        ]
    );
    assert!(rils_builtins::native_implements("TryFromIntError", "Copy"));
    assert!(rils_builtins::native_implements(
        "TryFromIntError",
        "PartialEq"
    ));
    assert!(rils_builtins::native_implements(
        "TryFromFloatError",
        "Copy"
    ));
    assert!(rils_builtins::native_implements(
        "TryFromFloatError",
        "PartialEq"
    ));

    let f32_to_bits = builtin_member("f32", "to_bits").expect("f32::to_bits");
    assert_eq!(f32_to_bits.kind, BuiltinMemberKind::Method);
    assert_eq!(f32_to_bits.signature.unwrap().result, TypePattern::U32);
    let f32_from_bits = builtin_member("f32", "from_bits").expect("f32::from_bits");
    assert_eq!(f32_from_bits.kind, BuiltinMemberKind::AssociatedFunction);
    assert_eq!(
        f32_from_bits.signature.unwrap().parameters,
        &[TypePattern::U32]
    );

    let f64_to_bits = builtin_member("f64", "to_bits").expect("f64::to_bits");
    assert_eq!(f64_to_bits.kind, BuiltinMemberKind::Method);
    assert_eq!(f64_to_bits.signature.unwrap().result, TypePattern::U64);
    let f64_from_bits = builtin_member("f64", "from_bits").expect("f64::from_bits");
    assert_eq!(f64_from_bits.kind, BuiltinMemberKind::AssociatedFunction);
    assert_eq!(
        f64_from_bits.signature.unwrap().parameters,
        &[TypePattern::U64]
    );

    let overflowing_add = INTEGER_INTRINSICS
        .iter()
        .find(|declaration| declaration.name == "overflowing_add")
        .expect("integer overflowing_add declaration");
    assert_eq!(
        overflowing_add.signature.result,
        TypePattern::Tuple(&[TypePattern::SelfType, TypePattern::Bool])
    );
    assert_eq!(
        builtin_member("i32", "BITS")
            .expect("integer BITS")
            .value_type,
        Some(TypePattern::U32)
    );
    assert_eq!(
        FLOAT_INTRINSICS
            .iter()
            .find(|declaration| declaration.name == "mul_add")
            .expect("float mul_add")
            .signature
            .parameters,
        &[TypePattern::SelfType, TypePattern::SelfType]
    );
    assert_eq!(
        builtin_member("f64", "NEG_INFINITY")
            .expect("float NEG_INFINITY")
            .documentation,
        "Negative infinity."
    );
}

#[test]
fn rust_numeric_definitions_cover_every_concrete_primitive() {
    fn primitive_impls(source: &str) -> Vec<String> {
        parse(lex(source).expect("numeric source lexes"))
            .expect("numeric source parses")
            .statements
            .into_iter()
            .filter_map(|statement| match statement {
                Stmt::Impl {
                    target: Type::Integer(kind),
                    trait_name: None,
                    ..
                } => Some(kind.name().to_owned()),
                Stmt::Impl {
                    target: Type::Float(kind),
                    trait_name: None,
                    ..
                } => Some(kind.name().to_owned()),
                _ => None,
            })
            .collect()
    }

    assert_eq!(
        primitive_impls(rils_stdlib::integer_definition!(decl_rils_source)),
        IntegerType::ALL
            .iter()
            .map(|kind| kind.name().to_owned())
            .collect::<Vec<_>>()
    );
    assert_eq!(
        primitive_impls(rils_stdlib::float_definition!(decl_rils_source)),
        [FloatType::F32, FloatType::F64]
            .iter()
            .map(|kind| kind.name().to_owned())
            .collect::<Vec<_>>()
    );
}

#[test]
fn declarations_report_member_and_runtime_coverage() {
    let iterator = builtin("Iterator").expect("Iterator declaration");

    assert!(iterator.contains_member("next"));
    assert!(!iterator.contains_member("missing"));
    assert!(iterator.member("next").unwrap().native_symbol.is_some());
}

#[test]
fn derived_vec_is_empty_has_no_numeric_id() {
    let member = builtin("Vec")
        .expect("Vec declaration")
        .member("is_empty")
        .expect("Vec::is_empty declaration");
    assert!(member.native_symbol.is_some());
    assert_eq!(member.receiver, Some(rils_builtins::ReceiverMode::Shared));
}

#[test]
fn trait_requirements_and_provided_methods_come_from_stdlib() {
    let iterator = builtin("Iterator").expect("Iterator declaration");
    assert!(iterator.member("next").expect("Iterator::next").required);
    assert_eq!(
        iterator
            .member("next")
            .expect("Iterator::next")
            .native_symbol,
        Some("Iterator::next")
    );
    assert!(
        iterator
            .members
            .iter()
            .filter(|member| member.kind == BuiltinMemberKind::Method && member.name != "next")
            .all(|member| !member.required)
    );
    let last = iterator.member("last").expect("Iterator::last");
    assert!(matches!(
        last.signature.expect("Iterator::last signature").result,
        TypePattern::Option(inner)
            if matches!(
                *inner,
                TypePattern::Associated {
                    trait_name: Some("Iterator"),
                    name: "Item",
                    ..
                }
            )
    ));
    let map = iterator.member("map").expect("Iterator::map");
    assert!(matches!(
        map.signature.expect("Iterator::map signature").parameters,
        [TypePattern::BoundGeneric {
            name: "F",
            bounds: [TypePattern::Named {
                path: "FnMut",
                arguments: [
                    TypePattern::Tuple([TypePattern::Associated {
                        trait_name: Some("Iterator"),
                        name: "Item",
                        ..
                    }]),
                    TypePattern::Generic("U")
                ]
            }]
        }]
    ));

    let into_iterator = builtin("IntoIterator").expect("IntoIterator declaration");
    assert!(
        builtin("Iterator")
            .expect("Iterator declaration")
            .member("into_iter")
            .is_none()
    );
    assert!(
        into_iterator
            .member("into_iter")
            .expect("IntoIterator::into_iter")
            .required
    );
}

#[test]
fn io_error_shapes_and_module_exports_come_from_stdlib() {
    let error = builtin("std::io::Error").expect("std::io::Error declaration");
    assert!(matches!(
        error.backend,
        rils_builtins::BuiltinBackend::Host("std::io")
    ));
    assert_eq!(
        error
            .members
            .iter()
            .filter(|member| member.kind == rils_builtins::BuiltinMemberKind::Field)
            .map(|member| member.name)
            .collect::<Vec<_>>(),
        ["kind", "message", "path"]
    );

    let error_kind = builtin("std::io::ErrorKind").expect("std::io::ErrorKind declaration");
    assert!(matches!(
        error_kind.backend,
        rils_builtins::BuiltinBackend::Host("std::io")
    ));
    assert!(error_kind.contains_member("NotFound"));
    assert!(error_kind.contains_member("Other"));
    assert!(builtin_module_members("std::io").contains(&"Error"));
    assert!(builtin_module_members("std::io").contains(&"ErrorKind"));
}
#[test]
fn exported_fn_trait_keeps_its_generic_contract() {
    for (name, supertrait) in [
        ("FnOnce", None),
        ("FnMut", Some("FnOnce<Args,Output>")),
        ("Fn", Some("FnMut<Args,Output>")),
    ] {
        let declaration =
            rils_builtins::builtin(name).expect("callable trait is exported by rils_stdlib");
        assert_eq!(declaration.kind, rils_builtins::BuiltinKind::Trait);
        assert_eq!(declaration.type_parameters, &["Args", "Output"]);
        assert!(declaration.members.is_empty());
        assert_eq!(
            declaration.supertraits,
            supertrait.map(|name| vec![name]).unwrap_or_default()
        );
        assert!(rils_builtins::builtin_module_members("core::ops").contains(&name));
    }
}
#[test]
fn native_private_storage_is_opaque() {
    assert!(rils_builtins::builtin("Rc").unwrap().opaque_native);
    assert!(rils_builtins::builtin("Vec").unwrap().opaque_native);
    assert!(rils_builtins::builtin("Box").unwrap().opaque_native);
    assert!(!rils_builtins::builtin("FormatError").unwrap().opaque_native);
}

#[test]
fn boxed_methods_are_exported_from_the_wrapper_definition() {
    let declaration = rils_builtins::builtin("Box").unwrap();
    let method = declaration
        .members
        .iter()
        .find(|member| member.name == "new")
        .expect("Box::new is exported");
    let signature = method.signature.as_ref().unwrap();
    assert_eq!(signature.parameters.len(), 1);
    assert_eq!(signature.result, rils_builtins::TypePattern::SelfType);
}

#[test]
fn sequence_backend_is_not_a_language_type_parameter() {
    let declaration = builtin("Vec").unwrap();
    assert_eq!(declaration.type_parameters, &["T"]);
    let source = declaration.source.unwrap();
    assert!(source.contains("struct Vec<T>"), "{source}");
    assert!(!source.contains("SequenceRead"));
    assert!(!source.contains("TruncateOutput"));
    assert!(!source.contains("SequenceTruncate"));
    for hidden in [
        "WriteOutput",
        "TakeOutput",
        "PopOutput",
        "SequenceTransfer",
        "SearchOutput",
        "ExtendOutput",
        "SequenceExtend",
        "SequenceIter",
        "SequenceIntoIter",
        "S::IntoIter",
        "rils_associated",
        "IterOutput",
        "SequenceSearch",
    ] {
        assert!(!source.contains(hidden));
    }
    assert!(!source.contains("rils_storage"));
    assert!(!source.contains("<T, S>"));
    for name in [
        "len",
        "is_empty",
        "clear",
        "truncate",
        "push",
        "insert",
        "pop",
        "remove",
        "swap_remove",
    ] {
        let member = builtin_member("Vec", name).unwrap();
        assert!(member.type_parameters.is_empty());
        assert!(member.native_symbol.is_some());
        if matches!(name, "clear" | "truncate") {
            let signature = member.signature.as_ref().unwrap();
            assert_eq!(signature.result, TypePattern::Unit);
            assert_eq!(signature.parameters.len(), usize::from(name == "truncate"));
        }
    }
}

#[test]
fn sequence_transfer_signatures_retain_element_parameters() {
    for (name, arity) in [("push", 1), ("insert", 2)] {
        let method = builtin_member("Vec", name).unwrap();
        let signature = method.signature.as_ref().unwrap();
        assert_eq!(signature.parameters.len(), arity);
        assert_eq!(signature.parameters[arity - 1], TypePattern::Generic("T"));
        assert_eq!(signature.result, TypePattern::Unit);
    }
    for name in ["remove", "swap_remove"] {
        let signature = builtin_member("Vec", name)
            .unwrap()
            .signature
            .as_ref()
            .unwrap();
        assert_eq!(signature.result, TypePattern::Generic("T"));
    }
    assert_eq!(
        builtin_member("Vec", "pop")
            .unwrap()
            .signature
            .as_ref()
            .unwrap()
            .result,
        TypePattern::Option(&TypePattern::Generic("T"))
    );
}

#[test]
fn native_callback_contracts_follow_declarations() {
    use rils_builtins::CallableTraitKind::{Mut, Once};
    for (symbol, expected) in [
        ("core::ops::apply_twice", &[(1, Mut)][..]),
        ("core::ops::combine", &[(2, Once)][..]),
        ("core::ops::chain", &[(0, Once), (2, Once)][..]),
    ] {
        let (signature, receiver) = rils_builtins::native_signature(symbol).unwrap();
        assert_eq!(receiver, 0);
        assert_eq!(signature.parameter_capabilities, expected);
    }
    for owner in rils_builtins::BUILTINS {
        for signature in owner
            .signature
            .into_iter()
            .chain(owner.members.iter().filter_map(|member| member.signature))
        {
            let mut seen = std::collections::HashSet::new();
            for &(index, _) in signature.parameter_capabilities {
                assert!(seen.insert(index), "{}: duplicate callback", owner.path);
                assert!(
                    matches!(
                        signature.parameters.get(index),
                        Some(rils_builtins::TypePattern::Function { .. })
                    ),
                    "{}: callback must have a function signature",
                    owner.path
                );
            }
        }
    }
}

#[test]
fn option_and_result_helper_methods_and_str_expect_are_exported() {
    use rils_builtins::CallableTraitKind::Once;

    for (owner, method) in [
        ("Option", "expect"),
        ("Result", "expect"),
        ("Result", "expect_err"),
    ] {
        let member = builtin_member(owner, method).unwrap();
        let sig = member.signature.as_ref().unwrap();
        assert_eq!(
            sig.parameters,
            &[TypePattern::Reference {
                mutable: false,
                inner: &TypePattern::Str,
            }],
            "{owner}::{method} should accept `&str`"
        );
        assert!(member.native_bridge);
        assert!(member.native_symbol.is_some());
    }

    for (owner, method, caps) in [
        ("Option", "unwrap_or_else", &[(0, Once)][..]),
        ("Option", "map_or", &[(1, Once)][..]),
        ("Option", "map_or_else", &[(0, Once), (1, Once)][..]),
        ("Option", "ok_or", &[][..]),
        ("Option", "ok_or_else", &[(0, Once)][..]),
        ("Option", "zip", &[][..]),
        ("Option", "is_some_and", &[(0, Once)][..]),
        ("Result", "unwrap_or_else", &[(0, Once)][..]),
        ("Result", "map_or", &[(1, Once)][..]),
        ("Result", "map_or_else", &[(0, Once), (1, Once)][..]),
        ("Result", "is_ok_and", &[(0, Once)][..]),
        ("Result", "is_err_and", &[(0, Once)][..]),
    ] {
        let member = builtin_member(owner, method).unwrap();
        assert!(member.native_bridge, "{owner}::{method}");
        let symbol = member.native_symbol.expect("native symbol");
        let (signature, receiver) = rils_builtins::native_signature(symbol).unwrap();
        assert_eq!(receiver, 1, "{owner}::{method}");
        assert_eq!(signature.parameter_capabilities, caps, "{owner}::{method}");
    }

    for (module, method) in [
        ("core::option", "as_ref"),
        ("core::option", "as_mut"),
        ("core::option", "unwrap_or_default"),
        ("core::option", "copied"),
        ("core::option", "cloned"),
        ("core::option", "flatten"),
        ("core::option", "transpose"),
        ("core::result", "as_ref"),
        ("core::result", "as_mut"),
        ("core::result", "unwrap_or_default"),
        ("core::result", "copied"),
        ("core::result", "cloned"),
        ("core::result", "flatten"),
        ("core::result", "transpose"),
    ] {
        let found = rils_builtins::BUILTIN_IMPLS
            .iter()
            .filter(|decl| {
                decl.module == module && decl.method_docs.iter().any(|(m, _)| *m == method)
            })
            .count();
        let expected_min = if matches!(method, "copied" | "cloned") {
            2
        } else {
            1
        };
        assert!(
            found >= expected_min,
            "expected at least {expected_min} inherent source impls for `{module}::{method}`, found {found}"
        );
    }
}

#[test]
fn vec_array_and_slice_helper_methods_and_traits_are_exported() {
    let vec_decl = builtin("Vec").expect("Vec declaration");
    for trait_name in [
        "Clone",
        "Eq",
        "Hash",
        "PartialEq",
        "Default",
        "IntoIterator",
    ] {
        assert!(
            vec_decl
                .trait_impls
                .iter()
                .any(|imp| imp.trait_name.ends_with(trait_name)),
            "Vec should declare trait impl `{trait_name}`"
        );
    }

    for method in ["with_capacity", "capacity", "reserve", "swap"] {
        let member =
            builtin_member("Vec", method).unwrap_or_else(|| panic!("missing native Vec::{method}"));
        assert!(
            member.native_symbol.is_some(),
            "Vec::{method} native symbol"
        );
    }

    for (module, method, expected_min) in [
        ("core::collections", "as_slice", 1),
        ("core::collections", "as_mut_slice", 1),
        ("core::collections", "get", 1),
        ("core::collections", "get_mut", 1),
        ("core::collections", "first", 1),
        ("core::collections", "first_mut", 1),
        ("core::collections", "last", 1),
        ("core::collections", "last_mut", 1),
        ("core::collections", "reverse", 1),
        ("core::collections", "retain", 1),
        ("core::collections", "sort_by", 1),
        ("core::collections", "sort", 1),
        ("core::collections", "dedup", 1),
        ("core::collections", "resize", 1),
        ("core::collections", "join", 2),
        ("core::array", "as_slice", 1),
        ("core::array", "as_mut_slice", 1),
        ("core::array", "get", 1),
        ("core::array", "get_mut", 1),
        ("core::array", "first", 1),
        ("core::array", "first_mut", 1),
        ("core::array", "last", 1),
        ("core::array", "last_mut", 1),
        ("core::array", "to_vec", 1),
        ("core::array", "join", 2),
        ("core::slice", "get", 1),
        ("core::slice", "get_mut", 1),
        ("core::slice", "first", 1),
        ("core::slice", "first_mut", 1),
        ("core::slice", "last", 1),
        ("core::slice", "last_mut", 1),
        ("core::slice", "to_vec", 1),
        ("core::slice", "join", 2),
        ("core::slice", "into_iter", 2),
    ] {
        let found = rils_builtins::BUILTIN_IMPLS
            .iter()
            .filter(|decl| {
                decl.module == module && decl.method_docs.iter().any(|(m, _)| *m == method)
            })
            .count();
        assert!(
            found >= expected_min,
            "expected at least {expected_min} source impls for `{module}::{method}`, found {found}"
        );
    }
}

#[test]
fn collection_traits_and_helper_methods_are_exported() {
    for (collection, expected_traits, forbidden_traits, expected_native_methods) in [
        (
            "HashMap",
            &["Clone", "PartialEq", "Eq", "Default", "IntoIterator"][..],
            &[][..],
            &["keys", "values", "values_mut", "retain"][..],
        ),
        (
            "BTreeMap",
            &["Clone", "PartialEq", "Eq", "Default", "IntoIterator"][..],
            &[][..],
            &[
                "keys",
                "values",
                "values_mut",
                "pop_first",
                "pop_last",
                "retain",
            ][..],
        ),
        (
            "HashSet",
            &["Clone", "PartialEq", "Eq", "Default", "IntoIterator"][..],
            &[][..],
            &["retain"][..],
        ),
        (
            "BTreeSet",
            &["Clone", "PartialEq", "Eq", "Default", "IntoIterator"][..],
            &[][..],
            &["pop_first", "pop_last", "retain"][..],
        ),
        (
            "BinaryHeap",
            &["Clone", "Default", "IntoIterator"][..],
            &["PartialEq", "Eq"][..],
            &["retain"][..],
        ),
    ] {
        let decl = builtin(collection).unwrap_or_else(|| panic!("missing `{collection}`"));
        for trait_name in expected_traits {
            assert!(
                decl.trait_impls
                    .iter()
                    .any(|imp| imp.trait_name.ends_with(trait_name)),
                "{collection} should declare trait impl `{trait_name}`"
            );
        }
        for trait_name in forbidden_traits {
            assert!(
                !decl
                    .trait_impls
                    .iter()
                    .any(|imp| imp.trait_name.ends_with(trait_name)),
                "{collection} should not declare trait impl `{trait_name}`"
            );
        }
        for method in expected_native_methods {
            let member = builtin_member(collection, method)
                .unwrap_or_else(|| panic!("missing native {collection}::{method}"));
            assert!(
                member.native_symbol.is_some(),
                "{collection}::{method} should expose a native symbol"
            );
        }
    }

    let heap_peek_count = rils_builtins::BUILTIN_IMPLS
        .iter()
        .filter(|decl| {
            decl.module == "core::collections"
                && decl.source.contains("BinaryHeap")
                && decl.method_docs.iter().any(|(m, _)| *m == "peek")
        })
        .count();
    assert_eq!(heap_peek_count, 1, "BinaryHeap::peek source impl");

    let debug_fmt = builtin_member("Debug", "fmt").expect("core::fmt::Debug::fmt");
    assert!(
        debug_fmt.native_symbol.is_some(),
        "Debug::fmt should expose a native context symbol"
    );
}

#[test]
fn iterator_adapters_consumers_sum_and_mut_self_alignment_are_exported() {
    let iterator = builtin("Iterator").expect("core::iter::Iterator");

    for method in ["any", "all", "find", "find_map", "position", "nth"] {
        let member = iterator
            .member(method)
            .unwrap_or_else(|| panic!("missing Iterator::{method}"));
        assert_eq!(
            member.receiver,
            Some(rils_builtins::ReceiverMode::Mutable),
            "Iterator::{method} should take &mut self"
        );
        assert!(!member.required, "Iterator::{method} should be a default");
        assert!(
            !member.native_bridge,
            "Iterator::{method} should remain a Rils-bodied default"
        );
    }

    for method in ["reduce", "partition", "sum"] {
        let member = iterator
            .member(method)
            .unwrap_or_else(|| panic!("missing Iterator::{method}"));
        assert_eq!(member.receiver, Some(rils_builtins::ReceiverMode::Owned));
        assert!(!member.required);
        assert!(!member.native_bridge);
    }

    for method in [
        "take",
        "skip",
        "enumerate",
        "map",
        "filter",
        "filter_map",
        "zip",
        "chain",
        "flat_map",
        "flatten",
        "take_while",
        "skip_while",
        "copied",
        "cloned",
        "min",
        "max",
    ] {
        let member = iterator
            .member(method)
            .unwrap_or_else(|| panic!("missing native default Iterator::{method}"));
        assert_eq!(member.receiver, Some(rils_builtins::ReceiverMode::Owned));
        assert!(!member.required);
        assert!(member.native_bridge, "Iterator::{method} should be native");
        assert_eq!(
            member.native_symbol,
            Some(format!("Iterator::{method}").as_str()),
            "Iterator::{method} native symbol"
        );
    }

    let sum_trait = builtin("Sum").expect("core::iter::Sum");
    assert_eq!(sum_trait.kind, BuiltinKind::Trait);
    assert_eq!(sum_trait.type_parameters, &["A"]);
    assert!(
        sum_trait
            .source
            .expect("Sum source")
            .contains("pub trait Sum<A=Self>"),
        "Sum should default A = Self"
    );
    assert!(
        BUILTIN_MODULES
            .iter()
            .find(|m| m.path == "core::iter")
            .expect("core::iter")
            .members
            .contains(&"Sum")
    );
    assert!(
        BUILTIN_MODULES
            .iter()
            .find(|m| m.path == "std::iter")
            .expect("std::iter")
            .members
            .contains(&"Sum")
    );
    assert!(
        !BUILTIN_MODULES
            .iter()
            .find(|m| m.path == "prelude")
            .expect("prelude")
            .members
            .contains(&"Sum"),
        "Sum should not be injected into prelude"
    );

    let sum_impl_count = rils_builtins::BUILTIN_IMPLS
        .iter()
        .filter(|decl| decl.module == "core::iter" && decl.id.contains("core::iter::Sum<"))
        .count();
    assert_eq!(
        sum_impl_count, 28,
        "14 numeric types x (owned + borrowed) Sum impls"
    );
}

#[test]
fn string_parse_methods_and_deref_are_exported() {
    for module in ["core::str", "std::str"] {
        let members = BUILTIN_MODULES
            .iter()
            .find(|m| m.path == module)
            .unwrap_or_else(|| panic!("missing module `{module}`"))
            .members;
        for name in ["FromStr", "ParseBoolError", "ParseCharError"] {
            assert!(
                members.contains(&name),
                "module `{module}` should export `{name}`"
            );
        }
    }
    for module in ["core::num", "std::num"] {
        let members = BUILTIN_MODULES
            .iter()
            .find(|m| m.path == module)
            .unwrap_or_else(|| panic!("missing module `{module}`"))
            .members;
        for name in [
            "ParseIntError",
            "ParseFloatError",
            "TryFromIntError",
            "TryFromFloatError",
        ] {
            assert!(
                members.contains(&name),
                "module `{module}` should export `{name}`"
            );
        }
    }
    let prelude = BUILTIN_MODULES
        .iter()
        .find(|m| m.path == "prelude")
        .expect("prelude")
        .members;
    for not_in_prelude in [
        "FromStr",
        "ParseIntError",
        "ParseFloatError",
        "ParseBoolError",
        "ParseCharError",
    ] {
        assert!(
            !prelude.contains(&not_in_prelude),
            "`{not_in_prelude}` must not be injected into prelude"
        );
    }

    let str_decl = builtin("str").expect("str");
    for (name, recv_only) in [
        ("as_bytes", true),
        ("rsplit_once", true),
        ("rsplit", true),
        ("split_whitespace", true),
        ("char_indices", true),
        ("match_indices", true),
        ("is_char_boundary", false),
        ("floor_char_boundary", false),
        ("ceil_char_boundary", false),
    ] {
        let member = str_decl
            .member(name)
            .unwrap_or_else(|| panic!("missing str::{name}"));
        assert_eq!(
            member.borrows_from_receiver_only, recv_only,
            "str::{name} borrows_from_receiver_only mismatch"
        );
    }

    let string_decl = builtin("string").expect("string");
    for name in [
        "with_capacity",
        "capacity",
        "reserve",
        "shrink_to_fit",
        "pop",
        "truncate",
        "insert",
        "insert_str",
        "remove",
        "split_off",
        "deref",
    ] {
        assert!(string_decl.member(name).is_some(), "missing string::{name}");
    }
    let deref_impl = string_decl
        .trait_impls
        .iter()
        .find(|impl_| impl_.trait_name == "Deref")
        .expect("string must implement Deref");
    assert_eq!(
        deref_impl.associated_types,
        &[("Target", rils_builtins::TypePattern::Str)],
        "string Deref::Target must be str"
    );

    for numeric in [
        "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize",
        "f32", "f64",
    ] {
        let decl = builtin(numeric).unwrap_or_else(|| panic!("missing {numeric}"));
        assert!(
            decl.trait_impls
                .iter()
                .any(|impl_| impl_.trait_name == "FromStr"),
            "{numeric} must implement FromStr"
        );
        let from_str = decl
            .member("from_str")
            .unwrap_or_else(|| panic!("missing {numeric}::from_str"));
        assert_eq!(from_str.trait_name, Some("FromStr"));
        assert!(from_str.native_symbol.is_some());
    }

    assert!(
        rils_builtins::BUILTIN_IMPLS
            .iter()
            .any(|decl| decl.module == "core::str" && decl.id.contains("implstr"))
    );
    assert!(
        rils_builtins::BUILTIN_IMPLS
            .iter()
            .any(|decl| decl.module == "core::string" && decl.id.contains("implstring"))
    );
    for target in ["forbool", "forchar", "forstring"] {
        assert!(
            rils_builtins::BUILTIN_IMPLS
                .iter()
                .any(|decl| decl.module == "core::str" && decl.id.contains(target)),
            "missing FromStr source impl for `{target}`"
        );
    }
}

#[test]
fn std_env_module_functions_and_var_error_contract() {
    let std_members = builtin_module_members("std");
    assert!(
        std_members.contains(&"env"),
        "`std` module must expose `env`: {std_members:?}"
    );
    assert_eq!(
        builtin_module_members("std::env"),
        &[
            "VarError",
            "arch",
            "args",
            "current_dir",
            "current_exe",
            "dll_extension",
            "dll_prefix",
            "dll_suffix",
            "exe_suffix",
            "family",
            "os",
            "temp_dir",
            "var",
            "vars",
        ]
    );
    assert!(
        rils_builtins::builtin_module_documentation("std::env").is_some(),
        "`std::env` must declare module documentation"
    );
    assert!(
        rils_builtins::standard_host_capabilities().contains(&"std::env"),
        "standard host capabilities must include `std::env`"
    );

    for name in [
        "args",
        "var",
        "vars",
        "current_dir",
        "current_exe",
        "temp_dir",
    ] {
        let path = format!("std::env::{name}");
        let decl = builtin(&path).unwrap_or_else(|| panic!("missing `{path}`"));
        assert_eq!(decl.kind, BuiltinKind::Function);
        assert_eq!(decl.backend, BuiltinBackend::Host("std::env"));
        assert!(
            decl.signature.is_some(),
            "`{path}` must declare a signature"
        );
        assert!(
            !decl.documentation.is_empty(),
            "`{path}` must declare documentation"
        );
    }

    for name in [
        "os",
        "family",
        "arch",
        "exe_suffix",
        "dll_prefix",
        "dll_suffix",
        "dll_extension",
    ] {
        let path = format!("std::env::{name}");
        let decl = builtin(&path).unwrap_or_else(|| panic!("missing `{path}`"));
        assert_eq!(decl.kind, BuiltinKind::Function);
        assert_eq!(decl.backend, BuiltinBackend::Runtime);
        assert_eq!(rils_builtins::native_symbol_capability(&path), None);
        assert!(
            decl.signature.is_some(),
            "`{path}` must declare a signature"
        );
        assert!(
            !decl.documentation.is_empty(),
            "`{path}` must declare documentation"
        );
    }

    let var_error = builtin("std::env::VarError").expect("missing `std::env::VarError`");
    assert_eq!(var_error.kind, BuiltinKind::Enum);
    for variant in ["NotPresent", "NotUnicode"] {
        let member = var_error
            .member(variant)
            .unwrap_or_else(|| panic!("missing `VarError::{variant}`"));
        assert_eq!(member.kind, BuiltinMemberKind::Variant);
    }
    for trait_name in ["Copy", "Clone", "PartialEq", "Eq", "Hash"] {
        assert!(
            var_error
                .trait_impls
                .iter()
                .any(|impl_| impl_.trait_name == trait_name),
            "`std::env::VarError` must implement `{trait_name}`"
        );
    }
    assert!(
        !builtin_module_members("prelude").contains(&"VarError"),
        "`VarError` must not be injected into prelude"
    );
}

#[test]
fn std_process_module_types_functions_and_utf8_helpers_contract() {
    let std_members = builtin_module_members("std");
    assert!(
        std_members.contains(&"process"),
        "`std` module must expose `process`: {std_members:?}"
    );
    assert_eq!(
        builtin_module_members("std::process"),
        &[
            "Child",
            "Command",
            "ExitStatus",
            "Output",
            "Stdio",
            "abort",
            "exit",
            "id"
        ]
    );
    assert!(
        rils_builtins::builtin_module_documentation("std::process").is_some(),
        "`std::process` must declare module documentation"
    );
    assert!(
        rils_builtins::standard_host_capabilities().contains(&"std::process"),
        "standard host capabilities must include `std::process`"
    );

    for name in ["id", "exit", "abort"] {
        let path = format!("std::process::{name}");
        let decl = builtin(&path).unwrap_or_else(|| panic!("missing `{path}`"));
        assert_eq!(decl.kind, BuiltinKind::Function);
        assert_eq!(decl.backend, BuiltinBackend::Host("std::process"));
        assert!(decl.signature.is_some());
        assert!(!decl.documentation.is_empty());
        assert_eq!(
            rils_builtins::native_symbol_capability(&path),
            Some("std::process")
        );
    }

    let command = builtin("std::process::Command").expect("missing `std::process::Command`");
    assert_eq!(command.kind, BuiltinKind::Struct);
    assert_eq!(command.backend, BuiltinBackend::Host("std::process"));
    assert!(command.opaque_native);
    for method in [
        "new",
        "arg",
        "args",
        "current_dir",
        "env",
        "env_remove",
        "env_clear",
        "stdin",
        "stdout",
        "stderr",
        "get_program",
        "spawn",
        "status",
        "output",
    ] {
        let member = command
            .member(method)
            .unwrap_or_else(|| panic!("missing `Command::{method}`"));
        let symbol = member.native_symbol.expect("native symbol");
        assert_eq!(
            rils_builtins::native_symbol_capability(symbol),
            Some("std::process")
        );
    }

    let child = builtin("std::process::Child").expect("missing `std::process::Child`");
    assert_eq!(child.kind, BuiltinKind::Struct);
    assert_eq!(child.backend, BuiltinBackend::Host("std::process"));
    assert!(child.opaque_native);
    for method in [
        "id",
        "wait",
        "try_wait",
        "wait_with_output",
        "kill",
        "write_stdin",
        "write_stdin_str",
        "close_stdin",
        "read_stdout",
        "read_stderr",
    ] {
        let member = child
            .member(method)
            .unwrap_or_else(|| panic!("missing `Child::{method}`"));
        let symbol = member.native_symbol.expect("native symbol");
        assert_eq!(
            rils_builtins::native_symbol_capability(symbol),
            Some("std::process")
        );
    }

    let exit_status =
        builtin("std::process::ExitStatus").expect("missing `std::process::ExitStatus`");
    assert_eq!(exit_status.kind, BuiltinKind::Struct);
    assert!(exit_status.member("success").is_some());
    assert!(exit_status.member("code").is_some());
    for trait_name in ["Clone", "PartialEq", "Eq", "Hash"] {
        assert!(
            exit_status
                .trait_impls
                .iter()
                .any(|impl_| impl_.trait_name == trait_name),
            "`std::process::ExitStatus` must implement `{trait_name}`"
        );
    }

    let output = builtin("std::process::Output").expect("missing `std::process::Output`");
    assert_eq!(output.kind, BuiltinKind::Struct);
    for field in ["status", "stdout", "stderr"] {
        let member = output
            .member(field)
            .unwrap_or_else(|| panic!("missing `Output.{field}`"));
        assert_eq!(member.kind, BuiltinMemberKind::Field);
    }

    let stdio = builtin("std::process::Stdio").expect("missing `std::process::Stdio`");
    assert_eq!(stdio.kind, BuiltinKind::Enum);
    for variant in ["Inherit", "Piped", "Null"] {
        let member = stdio
            .member(variant)
            .unwrap_or_else(|| panic!("missing `Stdio::{variant}`"));
        assert_eq!(member.kind, BuiltinMemberKind::Variant);
    }

    let string_decl = builtin("string").expect("missing `string`");
    assert!(string_decl.member("from_utf8").is_some());
    assert!(string_decl.member("from_utf8_lossy").is_some());

    for name in ["Command", "Child", "ExitStatus", "Output", "Stdio"] {
        assert!(
            !builtin_module_members("prelude").contains(&name),
            "`{name}` must not be injected into prelude"
        );
    }
}

#[test]
fn core_time_and_std_time_catalog_and_capability_contract() {
    assert!(builtin_module_members("core").contains(&"time"));
    assert!(builtin_module_members("std").contains(&"time"));
    assert_eq!(builtin_module_members("core::time"), &["Duration"]);
    assert_eq!(
        builtin_module_members("std::time"),
        &[
            "Duration",
            "Instant",
            "SystemTime",
            "SystemTimeError",
            "sleep"
        ]
    );
    assert!(rils_builtins::builtin_module_documentation("core::time").is_some());
    assert!(rils_builtins::builtin_module_documentation("std::time").is_some());
    assert!(rils_builtins::standard_host_capabilities().contains(&"std::time"));

    // Duration is host-independent (`BuiltinBackend::Runtime`).
    let duration = builtin("Duration").expect("missing `Duration`");
    assert_eq!(duration.kind, BuiltinKind::Struct);
    assert_eq!(duration.backend, BuiltinBackend::Runtime);
    assert!(duration.opaque_native);
    for method in [
        "new",
        "zero",
        "from_secs",
        "from_millis",
        "from_micros",
        "from_nanos",
        "from_secs_f64",
        "from_secs_f32",
        "is_zero",
        "as_secs",
        "subsec_millis",
        "subsec_micros",
        "subsec_nanos",
        "as_millis",
        "as_micros",
        "as_nanos",
        "as_secs_f64",
        "as_secs_f32",
        "checked_add",
        "checked_sub",
        "checked_mul",
        "checked_div",
        "saturating_add",
        "saturating_sub",
        "saturating_mul",
    ] {
        let member = duration
            .member(method)
            .unwrap_or_else(|| panic!("missing `Duration::{method}`"));
        let symbol = member.native_symbol.expect("Duration native symbol");
        assert_eq!(rils_builtins::native_symbol_capability(symbol), None);
    }
    for trait_name in [
        "Copy",
        "Clone",
        "PartialEq",
        "Eq",
        "PartialOrd",
        "Ord",
        "Hash",
        "Default",
        "Add",
    ] {
        assert!(
            duration
                .trait_impls
                .iter()
                .any(|impl_| impl_.trait_name == trait_name),
            "`Duration` must implement `{trait_name}`"
        );
    }

    // Clocks and sleep require `std::time`.
    let sleep = builtin("std::time::sleep").expect("missing `std::time::sleep`");
    assert_eq!(sleep.kind, BuiltinKind::Function);
    assert_eq!(sleep.backend, BuiltinBackend::Host("std::time"));
    assert_eq!(
        rils_builtins::native_symbol_capability("std::time::sleep"),
        Some("std::time")
    );

    let instant = builtin("std::time::Instant").expect("missing `std::time::Instant`");
    assert_eq!(instant.backend, BuiltinBackend::Host("std::time"));
    for method in [
        "now",
        "elapsed",
        "duration_since",
        "checked_duration_since",
        "saturating_duration_since",
        "checked_add",
        "checked_sub",
    ] {
        let symbol = instant
            .member(method)
            .unwrap_or_else(|| panic!("missing `Instant::{method}`"))
            .native_symbol
            .unwrap();
        assert_eq!(
            rils_builtins::native_symbol_capability(symbol),
            Some("std::time")
        );
    }

    let system_time = builtin("std::time::SystemTime").expect("missing `std::time::SystemTime`");
    assert_eq!(system_time.backend, BuiltinBackend::Host("std::time"));
    for method in [
        "now",
        "unix_epoch",
        "duration_since",
        "elapsed",
        "checked_add",
        "checked_sub",
    ] {
        let symbol = system_time
            .member(method)
            .unwrap_or_else(|| panic!("missing `SystemTime::{method}`"))
            .native_symbol
            .unwrap();
        assert_eq!(
            rils_builtins::native_symbol_capability(symbol),
            Some("std::time")
        );
    }

    let sys_err =
        builtin("std::time::SystemTimeError").expect("missing `std::time::SystemTimeError`");
    assert!(sys_err.member("duration").is_some());

    for name in ["Duration", "Instant", "SystemTime", "SystemTimeError"] {
        assert!(
            !builtin_module_members("prelude").contains(&name),
            "`{name}` must not be injected into prelude"
        );
    }
}

#[test]
fn core_path_std_path_and_fs_path_queries_contract() {
    assert!(builtin_module_members("core").contains(&"path"));
    assert!(builtin_module_members("std").contains(&"path"));
    assert_eq!(builtin_module_members("core::path"), &["PathBuf"]);
    assert_eq!(
        builtin_module_members("std::path"),
        &["PathBuf", "is_separator", "main_separator"]
    );
    assert!(rils_builtins::builtin_module_documentation("core::path").is_some());
    assert!(rils_builtins::builtin_module_documentation("std::path").is_some());

    // PathBuf and separator helpers are host-independent (`Runtime`, not in host capabilities).
    assert!(!rils_builtins::standard_host_capabilities().contains(&"std::path"));

    let path_buf = builtin("PathBuf").expect("missing `PathBuf`");
    assert_eq!(path_buf.kind, BuiltinKind::Struct);
    assert_eq!(path_buf.backend, BuiltinBackend::Runtime);
    assert!(path_buf.opaque_native);
    assert!(
        !path_buf
            .trait_impls
            .iter()
            .any(|impl_| impl_.trait_name == "Copy"),
        "`PathBuf` owns heap data and must not be `Copy`"
    );
    for trait_name in [
        "Clone",
        "Default",
        "PartialEq",
        "Eq",
        "PartialOrd",
        "Ord",
        "Hash",
        "Deref",
    ] {
        assert!(
            path_buf
                .trait_impls
                .iter()
                .any(|impl_| impl_.trait_name == trait_name),
            "`PathBuf` must implement `{trait_name}`"
        );
    }
    let deref_impl = path_buf
        .trait_impls
        .iter()
        .find(|impl_| impl_.trait_name == "Deref")
        .expect("PathBuf Deref");
    assert_eq!(
        deref_impl.associated_types,
        &[("Target", rils_builtins::TypePattern::Str)],
        "`PathBuf` Deref::Target must be `str`"
    );

    for (name, recv_only) in [
        ("new", false),
        ("as_str", true),
        ("into_string", false),
        ("is_empty", false),
        ("push", false),
        ("pop", false),
        ("set_file_name", false),
        ("set_extension", false),
        ("clear", false),
        ("join", false),
        ("with_file_name", false),
        ("with_extension", false),
        ("parent", false),
        ("file_name", true),
        ("file_stem", true),
        ("extension", true),
        ("is_absolute", false),
        ("is_relative", false),
        ("has_root", false),
        ("starts_with", false),
        ("ends_with", false),
        ("strip_prefix", false),
        ("components", false),
        ("ancestors", false),
    ] {
        let member = path_buf
            .member(name)
            .unwrap_or_else(|| panic!("missing `PathBuf::{name}`"));
        assert_eq!(
            member.borrows_from_receiver_only, recv_only,
            "`PathBuf::{name}` borrows_from_receiver_only mismatch"
        );
        let symbol = member
            .native_symbol
            .unwrap_or_else(|| panic!("missing native symbol for `PathBuf::{name}`"));
        assert_eq!(
            rils_builtins::native_symbol_capability(symbol),
            None,
            "`PathBuf::{name}` must not require a host capability"
        );
    }

    for func in ["std::path::main_separator", "std::path::is_separator"] {
        let decl = builtin(func).unwrap_or_else(|| panic!("missing `{func}`"));
        assert_eq!(decl.kind, BuiltinKind::Function);
        assert_eq!(decl.backend, BuiltinBackend::Runtime);
        assert_eq!(rils_builtins::native_symbol_capability(func), None);
    }

    // New `std::fs` path-probing, byte-reading, copy, and recursive removal helpers are gated by `std::fs`.
    for func in [
        "std::fs::is_file",
        "std::fs::is_dir",
        "std::fs::canonicalize",
        "std::fs::read",
        "std::fs::copy",
        "std::fs::remove_dir_all",
    ] {
        let decl = builtin(func).unwrap_or_else(|| panic!("missing `{func}`"));
        assert_eq!(decl.kind, BuiltinKind::Function);
        assert_eq!(decl.backend, BuiltinBackend::Host("std::fs"));
        assert_eq!(
            rils_builtins::native_symbol_capability(func),
            Some("std::fs")
        );
    }

    assert!(
        !builtin_module_members("prelude").contains(&"PathBuf"),
        "`PathBuf` must not be injected into prelude"
    );
}
