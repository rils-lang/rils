use super::{
    CompilationSession, Document, HostContexts, Project, Server, SourceId, Type, analysis,
    diagnostics, file_uri_to_path, function_declaration, offset, path_to_file_uri, position,
    project_session_name, workspace_projects,
};
mod associated_double_turbofish;
#[path = "builtin_impls.rs"]
mod builtin_impls;
mod capability_function_values;
mod collection_traits_and_methods;
mod declared_ranges;
mod external_function_exports;
mod generic_type_defaults;
mod hasher_methods;
mod impl_visibility_self_and_env;
mod iterator_adapters_and_consumers;
mod macro_delimiters_and_builtins;
mod map_set_borrowed_lookup_and_index;
mod native_callback;
mod option_result_methods;
mod pattern_sugar_and_destructuring;
mod prelude_scope;
mod string_escapes_and_raw_strings;
mod string_parse_methods_and_deref;
mod structural_sequences;
mod type_impl_callable_bounds;
mod vec_array_slice_methods;
use lsp_server::Connection;
use rils_frontend::FunctionSignature;
use rils_frontend::analysis::analyze_with_source_id_and_external_exports_and_host_types;
use rils_host::{HostCallKind, HostContract, HostReceiver, HostThreadAffinity, HostTypeTransport};
use serde_json::json;
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::Path,
};

#[path = "arithmetic_traits.rs"]
mod arithmetic_traits;
#[path = "associated_members.rs"]
mod associated_members;
#[path = "partial_order.rs"]
mod partial_order;
#[path = "unary_traits.rs"]
mod unary_traits;

fn hint_text(hint: &serde_json::Value) -> String {
    hint["label"]
        .as_array()
        .unwrap()
        .iter()
        .map(|part| part["value"].as_str().unwrap())
        .collect()
}

#[test]
fn positions_use_utf16_characters() {
    let source = "let 鍚嶅瓧 = \"馃榾\";\n鍚嶅瓧";
    for byte_offset in [0, 4, 10, source.len()] {
        let position = position(source, byte_offset);
        assert_eq!(offset(source, position[0], position[1]), byte_offset);
    }
}

#[test]
fn formats_higher_order_function_declarations() {
    let ty = Type::function(Vec::new(), Type::function(Vec::new(), Type::I32));
    assert_eq!(
        function_declaration("make_value", &ty),
        "fn make_value() -> fn() -> i32"
    );
}

#[test]
fn completes_and_describes_structural_native_trait_methods() {
    let text = include_str!("../fixtures/native_trait_methods.rils");
    let analyzed = rils_frontend::analysis::analyze(text).unwrap();
    assert!(
        analyzed.diagnostics.is_empty(),
        "{:?}",
        analyzed.diagnostics
    );
    let uri = "file:///native-trait-methods.rils".to_owned();
    let server = test_server(&uri, text, HostContract::new());
    for line in [4, 5] {
        let items = server
            .completion(&json!({
                "textDocument": { "uri": uri },
                "position": { "line": line, "character": 7 }
            }))
            .unwrap();
        assert!(
            items
                .as_array()
                .unwrap()
                .iter()
                .any(|item| completion_named(item, "hash")
                    && item["detail"].as_str().unwrap_or_default().contains("&mut")),
            "{items}"
        );
        let help = server
            .signature_help(&json!({
                "textDocument": { "uri": uri },
                "position": { "line": line, "character": 12 }
            }))
            .unwrap();
        assert!(
            help["signatures"][0]["label"]
                .as_str()
                .unwrap_or_default()
                .contains("hash"),
            "{help}"
        );
    }
}

#[test]
fn provides_signature_help_for_incomplete_user_calls() {
    let text = "fn add(left: i32, right: i32) -> i32 { left + right }\nadd(1, ";
    let uri = "file:///signature.rils".to_owned();
    let server = test_server(&uri, text, HostContract::new());

    let help = server
        .signature_help(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 1, "character": 7 }
        }))
        .unwrap();
    assert_eq!(help["signatures"][0]["label"], "fn add(i32, i32) -> i32");
    assert_eq!(help["activeParameter"], 1);
}

#[test]
fn provides_signature_help_for_host_functions() {
    let mut contract = HostContract::new();
    contract
        .register_function(
            100,
            "unity_engine::math::add",
            FunctionSignature::fixed(
                vec![
                    Type::Float(rils_frontend::FloatType::F32),
                    Type::Float(rils_frontend::FloatType::F32),
                ],
                Type::Float(rils_frontend::FloatType::F32),
            ),
            "unity.math",
        )
        .unwrap();
    let text = "use unity_engine::math as math;\nmath::add(1f32, ";
    let uri = "file:///host-signature.rils".to_owned();
    let server = test_server(&uri, text, contract);

    let help = server
        .signature_help(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 1, "character": 16 }
        }))
        .unwrap();
    assert_eq!(help["signatures"][0]["label"], "fn add(f32, f32) -> f32");
    assert_eq!(help["activeParameter"], 1);
}

#[test]
fn provides_all_host_overloads_in_signature_help() {
    let mut contract = HostContract::new();
    contract
        .register_value_type("unity_engine::Vector3", rils_host::HostValueLayout::F32x3)
        .unwrap();
    contract
        .register_function(
            110,
            "unity_engine::Vector3::new",
            FunctionSignature::fixed(
                vec![Type::Float(rils_frontend::FloatType::F32); 2],
                Type::named("unity_engine::Vector3"),
            ),
            "unity.math",
        )
        .unwrap();
    contract
        .register_function(
            111,
            "unity_engine::Vector3::new",
            FunctionSignature::fixed(
                vec![Type::Float(rils_frontend::FloatType::F32); 3],
                Type::named("unity_engine::Vector3"),
            ),
            "unity.math",
        )
        .unwrap();
    let text = "unity_engine::Vector3::new(1f32, ";
    let uri = "file:///host-overloads.rils".to_owned();
    let server = test_server(&uri, text, contract);

    let help = server
        .signature_help(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 0, "character": text.len() }
        }))
        .unwrap();
    assert_eq!(help["signatures"].as_array().unwrap().len(), 2);
    assert_eq!(
        help["signatures"][0]["label"],
        "fn new(f32, f32) -> unity_engine::Vector3"
    );
    assert_eq!(
        help["signatures"][1]["label"],
        "fn new(f32, f32, f32) -> unity_engine::Vector3"
    );
}

#[test]
fn provides_overloaded_host_receiver_signatures_without_the_receiver_parameter() {
    let mut contract = HostContract::new();
    contract
        .register_type(
            "unity_engine::Object",
            None::<&str>,
            HostTypeTransport::HostHandle,
        )
        .unwrap();
    for (id, parameter) in [
        (120, Type::Integer(rils_frontend::IntegerType::I32)),
        (121, Type::Float(rils_frontend::FloatType::F32)),
    ] {
        contract
            .register_function_with_options_and_receiver(
                id,
                "unity_engine::object::set_value",
                FunctionSignature::fixed(
                    vec![Type::named("unity_engine::Object"), parameter],
                    Type::Unit,
                ),
                "unity.object",
                HostCallKind::Direct,
                HostThreadAffinity::MainThread,
                Some(HostReceiver::RefMut),
            )
            .unwrap();
    }
    let text = "fn set(mut object: unity_engine::Object) { object.set_value(1i32); }";
    let cursor = text.find("set_value(").unwrap() + "set_value(".len();
    let uri = "file:///host-method-overloads.rils".to_owned();
    let server = test_server(&uri, text, contract);

    let help = server
        .signature_help(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 0, "character": cursor }
        }))
        .unwrap();
    assert_eq!(help["signatures"].as_array().unwrap().len(), 2);
    assert_eq!(help["signatures"][0]["label"], "fn set_value(f32) -> ()");
    assert_eq!(help["signatures"][1]["label"], "fn set_value(i32) -> ()");
}

#[test]
fn provides_signature_help_for_builtin_methods() {
    let text = "let text = \"alpha\";\ntext.replace(\"a\", ";
    let uri = "file:///builtin-signature.rils".to_owned();
    let server = test_server(&uri, text, HostContract::new());

    let help = server
        .signature_help(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 1, "character": 18 }
        }))
        .unwrap();
    assert_eq!(
        help["signatures"][0]["label"],
        "fn replace(&str, &str) -> string"
    );
    assert_eq!(help["activeParameter"], 1);
}

#[test]
fn provides_generic_signature_help_for_option_map() {
    let text = "fn double(value: i32) -> usize { 2usize }\nlet value = Some(1);\nvalue.map(";
    let uri = "file:///builtin-generic-signature.rils".to_owned();
    let server = test_server(&uri, text, HostContract::new());

    let help = server
        .signature_help(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 2, "character": 10 }
        }))
        .unwrap();
    assert_eq!(
        help["signatures"][0]["label"],
        "fn map(fn(i32) -> U) -> Option<U>"
    );
}

#[test]
fn provides_signature_help_for_integer_intrinsics() {
    let text = "let value: i32 = 1;\nvalue.checked_add(";
    let uri = "file:///integer-signature.rils".to_owned();
    let server = test_server(&uri, text, HostContract::new());

    let help = server
        .signature_help(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 1, "character": 18 }
        }))
        .unwrap();
    assert_eq!(
        help["signatures"][0]["label"],
        "fn checked_add(i32) -> Option<i32>"
    );
    assert_eq!(help["activeParameter"], 0);
}

fn test_server(uri: &str, text: &str, host_contract: HostContract) -> Server {
    let (connection, _client) = Connection::memory();
    let mut compilation = CompilationSession::default();
    let source_id = compilation.sources_mut().set_source(uri, text);
    let mut documents = HashMap::new();
    documents.insert(
        uri.to_owned(),
        Document {
            version: None,
            editor: Default::default(),
            source_id,
            text: text.into(),
            analysis: rils_frontend::analyze_with_host_and_source_id_and_external_exports(
                text,
                source_id,
                &host_contract,
                &HashMap::new(),
            )
            .map(std::sync::Arc::new),
        },
    );
    Server {
        connection,
        documents,
        workspace_documents: HashSet::new(),
        project_paths: Default::default(),
        hosts: HostContexts::with_loose(host_contract),
        projects: Vec::new(),
        compilation,
        next_source_id: source_id.0 + 1,
    }
}

#[test]
fn completes_manifest_enum_variants() {
    let mut contract = HostContract::new();
    contract
        .register_enum_type(
            "unity_engine::CameraType",
            rils_frontend::IntegerType::I32,
            false,
            [("Game".to_owned(), 1), ("SceneView".to_owned(), 2)],
        )
        .unwrap();
    let text = "unity_engine::CameraType::";
    let uri = "file:///host-enum-completion.rils".to_owned();
    let server = test_server(&uri, text, contract);

    let items = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 0, "character": text.len() }
        }))
        .unwrap();
    assert!(
        items.as_array().is_some_and(|items| {
            items.iter().any(|item| completion_named(item, "Game"))
                && items.iter().any(|item| completion_named(item, "SceneView"))
        }),
        "{items}"
    );
}

#[test]
fn completes_unqualified_bindings_keywords_traits_and_macros() {
    let text =
        "trait Printable {}\nfn compute(value: i32) -> i32 { let result = value; result }\npri\npu";
    let uri = "file:///unqualified-completion.rils".to_owned();
    let server = test_server(&uri, text, HostContract::new());
    let items = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 2, "character": 3 }
        }))
        .unwrap();
    assert!(
        items.as_array().is_some_and(|items| {
            items.iter().any(|item| completion_named(item, "print!"))
                && items.iter().any(|item| completion_named(item, "println!"))
        }),
        "{items}"
    );

    let items = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 3, "character": 2 }
        }))
        .unwrap();
    assert!(
        items
            .as_array()
            .is_some_and(|items| { items.iter().any(|item| completion_named(item, "pub")) }),
        "{items}"
    );

    let valid_text =
        "trait Printable {}\nfn compute(value: i32) -> i32 { let result = value; result }";
    let valid_uri = "file:///valid-completion.rils".to_owned();
    let valid_server = test_server(&valid_uri, valid_text, HostContract::new());
    let items = valid_server
        .completion(&json!({
            "textDocument": { "uri": valid_uri },
            "position": { "line": 1, "character": 55 }
        }))
        .unwrap();
    assert!(
        items
            .as_array()
            .is_some_and(|items| { items.iter().any(|item| completion_named(item, "result")) }),
        "{items}"
    );
}

#[test]
fn completes_struct_fields_after_member_access() {
    let text = "struct Point { x: i32, y: i32 }\nfn read(point: Point) { point. }";
    let uri = "file:///field-completion.rils".to_owned();
    let server = test_server(&uri, text, HostContract::new());
    let items = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": {
                "line": 1,
                "character": text.lines().nth(1).unwrap().find("point.").unwrap() + 6
            }
        }))
        .unwrap();
    assert!(
        items.as_array().is_some_and(|items| {
            items.iter().any(|item| completion_named(item, "x"))
                && items.iter().any(|item| completion_named(item, "y"))
                && items
                    .iter()
                    .filter(|item| completion_named(item, "x"))
                    .any(|item| item["kind"] == 5)
        }),
        "{items}"
    );
}

#[test]
fn host_enum_completion_describes_flags_and_script_methods() {
    let mut contract = HostContract::new();
    contract
        .register_enum_type(
            "unity_engine::HideFlags",
            rils_frontend::IntegerType::I32,
            true,
            [("None".to_owned(), 0), ("HideInHierarchy".to_owned(), 1)],
        )
        .unwrap();
    let text = r#"use unity_engine::HideFlags;
impl HideFlags {
    fn is_visible(&self) -> bool { true }
}
let flags = HideFlags::None;
flags.is"#;
    let uri = "file:///host-flags-completion.rils".to_owned();
    let server = test_server(&uri, text, contract);

    let methods = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 5, "character": 8 }
        }))
        .unwrap();
    assert!(
        methods.as_array().is_some_and(|items| {
            items.iter().any(|item| {
                completion_named(item, "is_visible")
                    && item["detail"] == "fn is_visible(&self) -> bool"
            })
        }),
        "{methods}"
    );

    let variants = server
        .completion(&json!({
            "textDocument": { "uri": "file:///host-flags-completion.rils" },
            "position": { "line": 4, "character": 23 }
        }))
        .unwrap();
    assert!(
        variants
            .as_array()
            .is_some_and(|items| items.iter().any(|item| {
                completion_named(item, "HideInHierarchy")
                    && item["documentation"]["value"]
                        .as_str()
                        .is_some_and(|value| value.contains("BitFlags"))
            })),
        "{variants}"
    );
}

#[test]
fn hover_describes_host_enums_and_variants() {
    let mut contract = HostContract::new();
    contract
        .register_enum_type(
            "unity_engine::HideFlags",
            rils_frontend::IntegerType::I32,
            true,
            [("None".to_owned(), 0), ("HideInHierarchy".to_owned(), 1)],
        )
        .unwrap();
    let text = "use unity_engine::HideFlags;\nlet flags = HideFlags::HideInHierarchy;";
    let uri = "file:///host-flags-hover.rils".to_owned();
    let server = test_server(&uri, text, contract);

    let type_offset = text.find("HideFlags").unwrap();
    let [line, character] = position(text, type_offset);
    let hover = server
        .hover(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": line, "character": character }
        }))
        .unwrap();
    assert_eq!(
        hover["contents"]["value"].as_str(),
        Some(
            "```rils\nunity_engine\n```\n\n```rils\n// host enum: i32, implements BitFlags\nenum HideFlags {\n    HideInHierarchy,\n    None,\n}\n```"
        )
    );

    let variant_offset = text.rfind("HideInHierarchy").unwrap();
    let [line, character] = position(text, variant_offset);
    let hover = server
        .hover(&json!({
            "textDocument": { "uri": "file:///host-flags-hover.rils" },
            "position": { "line": line, "character": character }
        }))
        .unwrap();
    assert_eq!(
        hover["contents"]["value"].as_str(),
        Some(
            "```rils\nunity_engine::HideFlags\n```\n\n```rils\nvariant HideFlags::HideInHierarchy = 0x1\n```"
        )
    );
}

fn completion_named(item: &serde_json::Value, name: &str) -> bool {
    item.get("filterText").unwrap_or(&item["label"]) == name
}

#[test]
fn hover_shows_expanded_type_aliases() {
    let text = "struct Wrapper<T> { value: T }\ntype ValueBox<T> = Wrapper<T>;\ntype IntBox = ValueBox<i32>;\nlet value: IntBox = Box { value: 1 };";
    let uri = "file:///aliases.rils".to_owned();
    let (connection, _client) = Connection::memory();
    let mut documents = HashMap::new();
    documents.insert(
        uri.clone(),
        Document {
            version: None,
            editor: Default::default(),
            source_id: SourceId::UNKNOWN,
            text: text.into(),
            analysis: rils_frontend::analysis::analyze(text).map(std::sync::Arc::new),
        },
    );
    let server = Server {
        connection,
        documents,
        workspace_documents: HashSet::new(),
        project_paths: Default::default(),
        hosts: HostContexts::default(),
        projects: Vec::new(),
        compilation: CompilationSession::default(),
        next_source_id: 1,
    };

    let hover = server
        .hover(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 2, "character": 5 }
        }))
        .unwrap();
    assert_eq!(
        hover
            .pointer("/contents/value")
            .and_then(|value| value.as_str()),
        Some("```rils\ncrate\n```\n\n```rils\ntype IntBox = Wrapper<i32>\n```")
    );
}

#[test]
fn hover_identifies_source_macro_declarations_and_invocations() {
    let source = include_str!("../../../../examples/macros.rils");
    let uri = "file:///macros.rils";
    let server = test_server(uri, source, HostContract::new());
    for offset in [
        source.find("choose_larger").unwrap(),
        source.find("choose_larger!").unwrap(),
    ] {
        let [line, character] = position(source, offset + 1);
        let hover = server.hover(&json!({"textDocument":{"uri":uri}, "position":{ "line":line, "character":character }})).unwrap();
        assert!(
            hover["contents"]["value"]
                .as_str()
                .unwrap()
                .contains("macro choose_larger!"),
            "{hover}"
        );
    }
}

#[test]
fn hover_keeps_builtin_types_compact() {
    let uri = "file:///builtin-hover.rils".to_owned();
    let server = test_server(&uri, "let value: u32 = 1;", HostContract::new());

    let hover = server
        .hover(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 0, "character": 11 }
        }))
        .unwrap();
    assert_eq!(
        hover["contents"]["value"].as_str(),
        Some(
            format!(
                "```rils\nu32\n```\n\n{}",
                rils_builtins::builtin("u32").unwrap().documentation.trim()
            )
            .as_str()
        )
    );
}

#[test]
fn hover_describes_manifest_host_types() {
    let text = "let value: unity_engine::GameObject = value;";
    let uri = "file:///host-type-hover.rils".to_owned();
    let mut contract = HostContract::new();
    contract
        .register_type(
            "unity_engine::Object",
            None::<&str>,
            HostTypeTransport::HostHandle,
        )
        .unwrap();
    contract
        .register_type(
            "unity_engine::GameObject",
            Some("unity_engine::Object"),
            HostTypeTransport::HostHandle,
        )
        .unwrap();
    let host_types = contract
        .types()
        .map(|declaration| declaration.name.clone())
        .collect::<HashSet<_>>();
    let (connection, _client) = Connection::memory();
    let mut documents = HashMap::new();
    documents.insert(
        uri.clone(),
        Document {
            version: None,
            editor: Default::default(),
            source_id: SourceId::UNKNOWN,
            text: text.into(),
            analysis: analyze_with_source_id_and_external_exports_and_host_types(
                text,
                SourceId::UNKNOWN,
                &HashMap::new(),
                &host_types,
                &HashMap::new(),
            )
            .map(std::sync::Arc::new),
        },
    );
    let server = Server {
        connection,
        documents,
        workspace_documents: HashSet::new(),
        project_paths: Default::default(),
        hosts: HostContexts::with_loose(contract),
        projects: Vec::new(),
        compilation: CompilationSession::default(),
        next_source_id: 1,
    };
    let [line, character] = position(text, text.find("GameObject").unwrap());
    let hover = server
        .hover(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": line, "character": character }
        }))
        .unwrap();
    assert!(
        hover["contents"]["value"]
            .as_str()
            .is_some_and(|value| { value.contains("struct GameObject") })
    );
}

#[test]
fn host_function_hover_groups_overloads_by_qualified_path() {
    let mut contract = HostContract::new();
    for (id, name, parameter) in [
        (130, "alpha::load", Type::I32),
        (
            131,
            "alpha::load",
            Type::Float(rils_frontend::FloatType::F32),
        ),
        (132, "beta::load", Type::Bool),
    ] {
        contract
            .register_function(
                id,
                name,
                FunctionSignature::fixed(vec![parameter], Type::Unit),
                "test.host",
            )
            .unwrap();
    }
    let text = "alpha::load(1i32);";
    let uri = "file:///qualified-host-overload-hover.rils".to_owned();
    let server = test_server(&uri, text, contract);
    let [line, character] = position(text, text.find("load").unwrap());

    let hover = server
        .hover(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": line, "character": character }
        }))
        .unwrap();
    let value = hover["contents"]["value"].as_str().unwrap();
    assert!(value.contains("fn alpha::load(i32) -> ()"), "{value}");
    assert!(value.contains("fn alpha::load(f32) -> ()"), "{value}");
    assert!(!value.contains("beta::load"), "{value}");
}

#[test]
fn lifecycle_fixture_infers_generated_unity_members_and_imported_types() {
    let source = host_binding_fixture("Lifecycle.rils");
    let contract = generated_host_fixture_contract();
    let host_functions = contract.signatures();
    let host_types = contract
        .types()
        .map(|declaration| declaration.name.clone())
        .collect::<HashSet<_>>();
    assert_eq!(
        host_functions
            .get("unity_engine::GameObject::transform")
            .map(|signature| signature.return_type.clone()),
        Some(Type::named("unity_engine::Transform"))
    );
    let analysis = analyze_with_source_id_and_external_exports_and_host_types(
        &source,
        SourceId::UNKNOWN,
        &host_functions,
        &host_types,
        &HashMap::new(),
    )
    .unwrap();
    let transform = analysis
        .symbols
        .iter()
        .find(|symbol| symbol.is_definition && symbol.name == "transform")
        .unwrap();
    assert_eq!(
        transform.inferred_type,
        Some(Type::named("unity_engine::Transform"))
    );
    let expected = analysis
        .symbols
        .iter()
        .find(|symbol| symbol.is_definition && symbol.name == "expected")
        .unwrap();
    assert_eq!(
        expected.inferred_type,
        Some(Type::named("unity_engine::Vector3"))
    );
    assert!(analysis.symbols.iter().any(|symbol| {
        symbol.name == "Vector2"
            && symbol.kind == rils_frontend::analysis::SymbolKind::Type
            && symbol.inferred_type == Some(Type::named("unity_engine::Vector2"))
    }));
}

#[test]
fn host_binding_fixtures_analyze_against_generated_unity_manifest() {
    let contract = generated_host_fixture_contract();

    for fixture in ["UnityStrings.rils", "UnityEnums.rils", "UnityFlags.rils"] {
        let source = host_binding_fixture(fixture);
        let analysis = rils_frontend::analyze_with_host_and_source_id_and_external_exports(
            &source,
            SourceId::UNKNOWN,
            &contract,
            &HashMap::new(),
        );
        assert!(analysis.is_ok(), "{fixture}: {analysis:?}");
        let analysis = analysis.unwrap();
        assert!(
            analysis.diagnostics.iter().all(|diagnostic| {
                diagnostic.severity != rils_frontend::analysis::DiagnosticSeverity::Error
            }),
            "{fixture} contains analyzer errors"
        );
        assert!(
            analysis.symbols.iter().all(|symbol| {
                symbol.span.start < symbol.span.end && symbol.span.end <= source.len()
            }),
            "{fixture} contains a synthetic or out-of-range editor symbol"
        );
        for symbol in analysis
            .symbols
            .iter()
            .filter(|symbol| symbol.kind == rils_frontend::analysis::SymbolKind::Variant)
        {
            assert_eq!(
                &source[symbol.span.start..symbol.span.end],
                symbol.name,
                "{fixture} variant token points at unrelated source"
            );
        }
        if fixture == "UnityFlags.rils" {
            assert_eq!(
                analysis
                    .symbols
                    .iter()
                    .filter(|symbol| {
                        symbol.kind == rils_frontend::analysis::SymbolKind::Variant
                            && symbol.name == "HideInHierarchy"
                    })
                    .count(),
                2,
                "expression and pattern variants must receive the same semantic classification"
            );
        }
    }
}

fn host_binding_fixture(name: &str) -> String {
    fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/host_bindings")
            .join(name),
    )
    .unwrap_or_else(|error| panic!("failed to read host binding fixture `{name}`: {error}"))
}

fn generated_host_fixture_contract() -> HostContract {
    use rils_frontend::{FloatType, IntegerType};
    use rils_host::HostValueLayout;

    let mut contract = HostContract::new();
    for name in ["unity_engine::GameObject", "unity_engine::Transform"] {
        contract
            .register_type(name, None::<&str>, HostTypeTransport::HostHandle)
            .unwrap();
    }
    contract
        .register_value_type("unity_engine::Vector2", HostValueLayout::F32x2)
        .unwrap();
    contract
        .register_value_type("unity_engine::Vector3", HostValueLayout::F32x3)
        .unwrap();
    contract
        .register_enum_type(
            "unity_engine::CameraType",
            IntegerType::I32,
            false,
            [("Game".to_owned(), 1), ("SceneView".to_owned(), 2)],
        )
        .unwrap();
    contract
        .register_enum_type(
            "unity_engine::HideFlags",
            IntegerType::I32,
            true,
            [("None".to_owned(), 0), ("HideInHierarchy".to_owned(), 1)],
        )
        .unwrap();

    let f32_type = Type::Float(FloatType::F32);
    for (id, name, receiver, receiver_kind, return_type) in [
        (
            1,
            "unity_engine::GameObject::transform",
            "unity_engine::GameObject",
            HostReceiver::Ref,
            Type::named("unity_engine::Transform"),
        ),
        (
            2,
            "unity_engine::Transform::local_position",
            "unity_engine::Transform",
            HostReceiver::Ref,
            Type::named("unity_engine::Vector3"),
        ),
        (
            3,
            "unity_engine::Vector2::magnitude",
            "unity_engine::Vector2",
            HostReceiver::Ref,
            f32_type.clone(),
        ),
        (
            4,
            "unity_engine::Vector3::x",
            "unity_engine::Vector3",
            HostReceiver::Ref,
            f32_type.clone(),
        ),
    ] {
        contract
            .register_function_with_options_and_receiver(
                id,
                name,
                FunctionSignature::fixed(vec![Type::named(receiver)], return_type),
                "unity.fixture",
                HostCallKind::Direct,
                HostThreadAffinity::MainThread,
                Some(receiver_kind),
            )
            .unwrap();
    }
    contract
        .register_function_with_options_and_receiver(
            5,
            "unity_engine::Transform::set_local_position",
            FunctionSignature::fixed(
                vec![
                    Type::named("unity_engine::Transform"),
                    Type::named("unity_engine::Vector3"),
                ],
                Type::Unit,
            ),
            "unity.fixture",
            HostCallKind::Direct,
            HostThreadAffinity::MainThread,
            Some(HostReceiver::RefMut),
        )
        .unwrap();
    for (id, name, width, result) in [
        (6, "unity_engine::Vector2::new", 2, "unity_engine::Vector2"),
        (7, "unity_engine::Vector3::new", 3, "unity_engine::Vector3"),
    ] {
        contract
            .register_function(
                id,
                name,
                FunctionSignature::fixed(vec![f32_type.clone(); width], Type::named(result)),
                "unity.fixture",
            )
            .unwrap();
    }
    contract
        .register_function(
            8,
            "unity_engine::strings::echo",
            FunctionSignature::fixed(vec![Type::String], Type::String),
            "unity.fixture",
        )
        .unwrap();

    let bytes = contract.to_manifest_bytes().unwrap();
    HostContract::from_manifest_bytes(&bytes).unwrap()
}

#[test]
fn hover_shows_enum_record_field_variant_context() {
    let text = "enum Test {\n    Foo { x: i32, y: i32 },\n}";
    let uri = "file:///enum-record-field-hover.rils".to_owned();
    let server = test_server(&uri, text, HostContract::new());
    let [line, character] = position(text, text.find("x:").unwrap());

    let hover = server
        .hover(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": line, "character": character }
        }))
        .unwrap();
    assert_eq!(
        hover["contents"]["value"].as_str(),
        Some("```rils\nTest::Foo\n```\n\n```rils\nx: i32\n```")
    );
}

#[test]
fn hover_preserves_public_declaration_keywords() {
    let text = "pub struct Item;\npub enum State { Idle }\npub fn ready() -> State { State::Idle }";
    let uri = "file:///public-hover.rils".to_owned();
    let server = test_server(&uri, text, HostContract::new());

    for (name, detail) in [
        ("Item", "pub struct Item"),
        ("State", "pub enum State {\n    Idle,\n}"),
        ("ready", "pub fn ready() -> State"),
    ] {
        let [line, character] = position(text, text.find(name).unwrap());
        let hover = server
            .hover(&json!({
                "textDocument": { "uri": uri },
                "position": { "line": line, "character": character }
            }))
            .unwrap();
        assert_eq!(
            hover["contents"]["value"].as_str(),
            Some(format!("```rils\ncrate\n```\n\n```rils\n{detail}\n```").as_str())
        );
    }
}

#[test]
fn classifies_self_receivers_and_references_as_keywords() {
    let text = r#"struct Counter { value: i32 }
impl Counter {
    fn read(&self) -> i32 {
        self.value
    }
}"#;
    let uri = "file:///self-keyword.rils".to_owned();
    let server = test_server(&uri, text, HostContract::new());

    let tokens = server
        .semantic_tokens(&json!({ "textDocument": { "uri": uri } }))
        .unwrap();
    let self_tokens = tokens["data"]
        .as_array()
        .expect("semantic token data")
        .chunks_exact(5)
        .filter(|token| token[2] == 4 && token[3] == 11)
        .count();

    assert_eq!(self_tokens, 2, "{tokens}");
}

#[test]
fn resolves_self_types_and_associated_method_paths() {
    let text = r#"struct Counter { value: i32 }
impl Counter {
    fn new(value: i32) -> Self {
        Self { value: value }
    }
    fn answer() -> Self {
        Self::new(42)
    }
}"#;
    let uri = "file:///self-type.rils".to_owned();
    let server = test_server(&uri, text, HostContract::new());

    let self_type_offset = text.find("-> Self").expect("Self return type") + 3;
    let self_type_position = position(text, self_type_offset);
    let hover = server
        .hover(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": self_type_position[0], "character": self_type_position[1] }
        }))
        .unwrap();
    assert_eq!(
        hover["contents"]["value"].as_str(),
        Some("```rils\ncrate\n```\n\n```rils\nstruct Counter {\n    value: i32,\n}\n```")
    );
    let definition = server
        .definition(
            &json!({
                "textDocument": { "uri": uri },
                "position": { "line": self_type_position[0], "character": self_type_position[1] }
            }),
            true,
        )
        .unwrap();
    assert_eq!(
        definition["range"]["start"],
        json!({ "line": 0, "character": 7 })
    );

    let method_offset = text.find("Self::new").expect("Self associated method") + 6;
    let method_position = position(text, method_offset);
    let hover = server
        .hover(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": method_position[0], "character": method_position[1] }
        }))
        .unwrap();
    assert_eq!(
        hover["contents"]["value"].as_str(),
        Some("```rils\nCounter\n```\n\n```rils\nfn new(value: i32) -> Self\n```")
    );
    let definition = server
        .definition(
            &json!({
                "textDocument": { "uri": uri },
                "position": { "line": method_position[0], "character": method_position[1] }
            }),
            true,
        )
        .unwrap();
    assert_eq!(
        definition["range"]["start"],
        json!({ "line": 2, "character": 7 })
    );
}

#[test]
fn completes_host_modules_functions_and_aliases() {
    let mut contract = HostContract::new();
    contract
        .register_function(
            100,
            "unity_engine::math::add",
            FunctionSignature::fixed(vec![Type::I32, Type::I32], Type::I32),
            "unity.math",
        )
        .unwrap();
    contract
        .register_function(
            101,
            "unity_engine::math::subtract",
            FunctionSignature::fixed(vec![Type::I32, Type::I32], Type::I32),
            "unity.math",
        )
        .unwrap();
    contract
        .register_function(
            102,
            "unity_engine::time::frame_count",
            FunctionSignature::fixed(Vec::new(), Type::Integer(rils_frontend::IntegerType::U64)),
            "unity.time",
        )
        .unwrap();
    let host_functions = contract
        .functions()
        .map(|function| (function.name.clone(), function.signature.clone()))
        .collect::<HashMap<_, _>>();
    let text = "use unity_engine::math as math;\nmath::a";
    let uri = "file:///completion.rils".to_owned();
    let (connection, _client) = Connection::memory();
    let mut documents = HashMap::new();
    documents.insert(
        uri.clone(),
        Document {
            version: None,
            editor: Default::default(),
            source_id: SourceId::UNKNOWN,
            text: text.into(),
            analysis: rils_frontend::analysis::analyze_with_host_functions(text, &host_functions)
                .map(std::sync::Arc::new),
        },
    );
    let server = Server {
        connection,
        documents,
        workspace_documents: HashSet::new(),
        project_paths: Default::default(),
        hosts: HostContexts::with_loose(contract),
        projects: Vec::new(),
        compilation: CompilationSession::default(),
        next_source_id: 1,
    };

    let functions = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 1, "character": 7 }
        }))
        .unwrap();
    assert_eq!(functions.as_array().unwrap().len(), 1);
    assert_eq!(functions[0]["label"], "fn add(i32, i32) -> i32");
    assert_eq!(functions[0]["insertText"], "add");
    assert_eq!(functions[0]["detail"], "fn add(i32, i32) -> i32");
    assert!(
        functions[0]
            .pointer("/documentation/value")
            .and_then(|value| value.as_str())
            .is_some_and(|value| value.contains("unity.math"))
    );

    let modules = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 0, "character": 18 }
        }))
        .unwrap();
    assert!(
        modules
            .as_array()
            .is_some_and(|items| items.iter().any(|item| item["label"] == "math"))
    );
}

#[test]
fn completes_inherited_methods_for_named_host_types() {
    let mut contract = HostContract::new();
    contract
        .register_type(
            "unity_engine::Object",
            None::<String>,
            HostTypeTransport::HostHandle,
        )
        .unwrap();
    contract
        .register_type(
            "unity_engine::GameObject",
            Some("unity_engine::Object"),
            HostTypeTransport::HostHandle,
        )
        .unwrap();
    contract
        .register_function(
            110,
            "unity_engine::object::get",
            FunctionSignature::fixed(Vec::new(), Type::named("unity_engine::GameObject")),
            "unity.object",
        )
        .unwrap();
    contract
        .register_function_with_options_and_receiver(
            111,
            "unity_engine::object::instance_id",
            FunctionSignature::fixed(vec![Type::named("unity_engine::Object")], Type::I32),
            "unity.object",
            HostCallKind::Direct,
            HostThreadAffinity::MainThread,
            Some(HostReceiver::Ref),
        )
        .unwrap();

    let host_functions = contract.signatures();
    let host_types = contract
        .types()
        .map(|declaration| declaration.name.clone())
        .collect::<HashSet<_>>();
    let text =
        "use unity_engine::*;\nfn inspect(object: GameObject) {\n    object.instance_id();\n}";
    let uri = "file:///named-host-completion.rils".to_owned();
    let (connection, _client) = Connection::memory();
    let mut documents = HashMap::new();
    documents.insert(
        uri.clone(),
        Document {
            version: None,
            editor: Default::default(),
            source_id: SourceId::UNKNOWN,
            text: text.into(),
            analysis: rils_frontend::analysis::analyze_with_host_declarations(
                text,
                &host_functions,
                &host_types,
            )
            .map(std::sync::Arc::new),
        },
    );
    let server = Server {
        connection,
        documents,
        workspace_documents: HashSet::new(),
        project_paths: Default::default(),
        hosts: HostContexts::with_loose(contract),
        projects: Vec::new(),
        compilation: CompilationSession::default(),
        next_source_id: 1,
    };

    let methods = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 2, "character": 14 }
        }))
        .unwrap();
    assert!(
        methods
            .as_array()
            .is_some_and(|items| items.iter().any(|item| {
                completion_named(item, "instance_id")
                    && item["detail"] == "fn instance_id(&self) -> i32"
            })),
        "{methods}"
    );
}

#[test]
fn completes_integer_intrinsic_methods_and_associated_functions() {
    let text = "let value: i32 = 1;\nvalue.checked_add(1i32);\ni16::try_from(1usize);\ni16::M;";
    let uri = "file:///intrinsics.rils".to_owned();
    let (connection, _client) = Connection::memory();
    let mut documents = HashMap::new();
    documents.insert(
        uri.clone(),
        Document {
            version: None,
            editor: Default::default(),
            source_id: SourceId::UNKNOWN,
            text: text.into(),
            analysis: rils_frontend::analysis::analyze(text).map(std::sync::Arc::new),
        },
    );
    let server = Server {
        connection,
        documents,
        workspace_documents: HashSet::new(),
        project_paths: Default::default(),
        hosts: HostContexts::default(),
        projects: Vec::new(),
        compilation: CompilationSession::default(),
        next_source_id: 1,
    };

    let methods = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 1, "character": 11 }
        }))
        .unwrap();
    assert!(
        methods.as_array().is_some_and(|items| {
            items
                .iter()
                .any(|item| completion_named(item, "checked_add"))
                && items
                    .iter()
                    .any(|item| completion_named(item, "checked_pow"))
        }),
        "{methods}"
    );

    let associated = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 2, "character": 9 }
        }))
        .unwrap();
    assert!(completion_named(&associated[0], "try_from"));

    let constants = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 3, "character": 6 }
        }))
        .unwrap();
    assert!(constants.as_array().is_some_and(|items| {
        items
            .iter()
            .any(|item| item["label"] == "MIN" && item["kind"] == 21)
            && items.iter().any(|item| item["label"] == "MAX")
    }));
}

#[test]
fn completes_float_intrinsic_methods() {
    let text = "let value: f32 = 1f32;\nvalue.s;\nf32::INFINITY;";
    let uri = "file:///float-intrinsics.rils".to_owned();
    let (connection, _client) = Connection::memory();
    let mut documents = HashMap::new();
    let document_analysis =
        rils_frontend::analysis::analyze_with_source_id(text, SourceId::new(1), &HashMap::new());
    assert!(document_analysis.is_ok(), "{document_analysis:?}");
    documents.insert(
        uri.clone(),
        Document {
            version: None,
            editor: Default::default(),
            source_id: SourceId::new(1),
            text: text.into(),
            analysis: document_analysis.map(std::sync::Arc::new),
        },
    );
    let server = Server {
        connection,
        documents,
        workspace_documents: HashSet::new(),
        project_paths: Default::default(),
        hosts: HostContexts::default(),
        projects: Vec::new(),
        compilation: CompilationSession::default(),
        next_source_id: 2,
    };

    let completion = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 1, "character": 7 }
        }))
        .unwrap();
    assert!(
        completion.as_array().is_some_and(|items| {
            items.iter().any(|item| completion_named(item, "sqrt"))
                && items.iter().any(|item| completion_named(item, "signum"))
        }),
        "{completion}"
    );

    let constants = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 2, "character": 7 }
        }))
        .unwrap();
    assert!(constants.as_array().is_some_and(|items| {
        items
            .iter()
            .any(|item| item["label"] == "INFINITY" && item["kind"] == 21)
    }));
}

#[test]
fn completes_numeric_conversions_float_bits_and_core_num_errors() {
    let text = "let f: f32 = 1.0f32;\nf.to;\nf32::f;\nlet d: f64 = 1.0f64;\nd.to;\nf64::f;\ni32::try;\ncore::num::T;";
    let uri = "file:///num-conversions.rils".to_owned();
    let (connection, _client) = Connection::memory();
    let mut documents = HashMap::new();
    let document_analysis =
        rils_frontend::analysis::analyze_with_source_id(text, SourceId::new(1), &HashMap::new());
    assert!(document_analysis.is_ok(), "{document_analysis:?}");
    documents.insert(
        uri.clone(),
        Document {
            version: None,
            editor: Default::default(),
            source_id: SourceId::new(1),
            text: text.into(),
            analysis: document_analysis.map(std::sync::Arc::new),
        },
    );
    let server = Server {
        connection,
        documents,
        workspace_documents: HashSet::new(),
        project_paths: Default::default(),
        hosts: HostContexts::default(),
        projects: Vec::new(),
        compilation: CompilationSession::default(),
        next_source_id: 2,
    };

    let f32_methods = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 1, "character": 4 }
        }))
        .unwrap();
    assert!(
        f32_methods.as_array().is_some_and(|items| {
            items.iter().any(|item| completion_named(item, "to_f64"))
                && items.iter().any(|item| completion_named(item, "to_bits"))
        }),
        "{f32_methods}"
    );

    let f32_assoc = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 2, "character": 6 }
        }))
        .unwrap();
    assert!(
        f32_assoc
            .as_array()
            .is_some_and(|items| items.iter().any(|item| completion_named(item, "from_bits"))),
        "{f32_assoc}"
    );

    let f64_methods = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 4, "character": 4 }
        }))
        .unwrap();
    assert!(
        f64_methods.as_array().is_some_and(|items| {
            items.iter().any(|item| completion_named(item, "to_f32"))
                && items.iter().any(|item| completion_named(item, "to_bits"))
        }),
        "{f64_methods}"
    );

    let f64_assoc = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 5, "character": 6 }
        }))
        .unwrap();
    assert!(
        f64_assoc
            .as_array()
            .is_some_and(|items| items.iter().any(|item| completion_named(item, "from_bits"))),
        "{f64_assoc}"
    );

    let int_assoc = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 6, "character": 8 }
        }))
        .unwrap();
    assert!(
        int_assoc.as_array().is_some_and(|items| {
            items.iter().any(|item| completion_named(item, "try_from"))
                && items
                    .iter()
                    .any(|item| completion_named(item, "try_from_f32"))
                && items
                    .iter()
                    .any(|item| completion_named(item, "try_from_f64"))
        }),
        "{int_assoc}"
    );

    let num_types = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 7, "character": 12 }
        }))
        .unwrap();
    assert!(
        num_types.as_array().is_some_and(|items| {
            items
                .iter()
                .any(|item| completion_named(item, "TryFromIntError"))
                && items
                    .iter()
                    .any(|item| completion_named(item, "TryFromFloatError"))
        }),
        "{num_types}"
    );
}

#[test]
fn completes_builtin_members_for_values_and_expressions() {
    let text = r#"let text = "alpha";
text."#;
    let uri = "file:///builtin-members.rils".to_owned();
    let (connection, _client) = Connection::memory();
    let mut documents = HashMap::new();
    documents.insert(
        uri.clone(),
        Document {
            version: None,
            editor: Default::default(),
            source_id: SourceId::new(1),
            text: text.into(),
            analysis: rils_frontend::analysis::analyze_with_source_id(
                text,
                SourceId::new(1),
                &HashMap::new(),
            )
            .map(std::sync::Arc::new),
        },
    );
    let server = Server {
        connection,
        documents,
        workspace_documents: HashSet::new(),
        project_paths: Default::default(),
        hosts: HostContexts::default(),
        projects: Vec::new(),
        compilation: CompilationSession::default(),
        next_source_id: 2,
    };
    let complete = |line, character| {
        server
            .completion(&json!({
                "textDocument": { "uri": uri },
                "position": { "line": line, "character": character }
            }))
            .unwrap()
    };
    let string_items = complete(1, 5);
    assert!(
        string_items.as_array().is_some_and(|items| {
            items
                .iter()
                .any(|item| completion_named(item, "starts_with"))
                && items.iter().any(|item| completion_named(item, "chars"))
                && items.iter().any(|item| completion_named(item, "split"))
                && items
                    .iter()
                    .any(|item| completion_named(item, "to_uppercase"))
        }),
        "{string_items}"
    );

    let expression_text = "Some(1).";
    let expression_uri = "file:///builtin-expression.rils".to_owned();
    let (connection, _client) = Connection::memory();
    let mut documents = HashMap::new();
    documents.insert(
        expression_uri.clone(),
        Document {
            version: None,
            editor: Default::default(),
            source_id: SourceId::new(2),
            text: expression_text.into(),
            analysis: rils_frontend::analysis::analyze_with_source_id(
                expression_text,
                SourceId::new(2),
                &HashMap::new(),
            )
            .map(std::sync::Arc::new),
        },
    );
    let expression_server = Server {
        connection,
        documents,
        workspace_documents: HashSet::new(),
        project_paths: Default::default(),
        hosts: HostContexts::default(),
        projects: Vec::new(),
        compilation: CompilationSession::default(),
        next_source_id: 3,
    };
    let option_items = expression_server
        .completion(&json!({
            "textDocument": { "uri": expression_uri },
            "position": { "line": 0, "character": 8 }
        }))
        .unwrap();
    assert!(
        option_items.as_array().is_some_and(|items| {
            items.iter().any(|item| completion_named(item, "unwrap"))
                && items.iter().any(|item| completion_named(item, "unwrap_or"))
                && items.iter().any(|item| completion_named(item, "map"))
                && items.iter().any(|item| completion_named(item, "and_then"))
                && items.iter().any(|item| completion_named(item, "or_else"))
        }),
        "{option_items}"
    );
}

#[test]
fn completes_members_from_the_last_valid_prefix_after_an_unrelated_parse_error() {
    let text = "let value = 1;\nlet incomplete = ;\nvalue.";
    let uri = "file:///recovered-member-completion.rils";
    let server = test_server(uri, text, HostContract::new());
    assert!(analysis(server.documents.get(uri).unwrap()).is_none());

    let items = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 2, "character": 6 }
        }))
        .unwrap();
    assert!(
        items.as_array().is_some_and(|items| items
            .iter()
            .any(|item| completion_named(item, "checked_add"))),
        "{items}"
    );
}

#[test]
fn completes_hash_collection_types_constructors_and_members() {
    let module_uri = "file:///hash-module.rils";
    let module_server = test_server(module_uri, "std::collections::", HostContract::new());
    let module_items = module_server
        .completion(&json!({
            "textDocument": { "uri": module_uri },
            "position": { "line": 0, "character": 18 }
        }))
        .unwrap();
    assert!(
        module_items.as_array().is_some_and(|items| {
            items.iter().any(|item| item["label"] == "HashMap")
                && items.iter().any(|item| item["label"] == "HashSet")
        }),
        "{module_items}"
    );

    let constructor_uri = "file:///hash-constructor.rils";
    let constructor_server = test_server(constructor_uri, "HashMap::", HostContract::new());
    let constructor_items = constructor_server
        .completion(&json!({
            "textDocument": { "uri": constructor_uri },
            "position": { "line": 0, "character": 9 }
        }))
        .unwrap();
    assert!(
        constructor_items
            .as_array()
            .is_some_and(|items| { items.iter().any(|item| completion_named(item, "new")) }),
        "{constructor_items}"
    );

    let member_uri = "file:///hash-members.rils";
    let member_text = "let mut map: HashMap<string, i32> = HashMap::new();\nmap.";
    let member_server = test_server(member_uri, member_text, HostContract::new());
    let member_items = member_server
        .completion(&json!({
            "textDocument": { "uri": member_uri },
            "position": { "line": 1, "character": 4 }
        }))
        .unwrap();
    assert!(
        member_items.as_array().is_some_and(|items| {
            items
                .iter()
                .any(|item| completion_named(item, "contains_key"))
                && items
                    .iter()
                    .any(|item| completion_named(item, "get_cloned"))
                && items
                    .iter()
                    .any(|item| completion_named(item, "values_cloned"))
        }),
        "{member_items}"
    );
}

#[test]
fn completes_built_in_iterator_consumers_and_adapters() {
    let text = r#"let iterator = "abc".chars();
iterator."#;
    let uri = "file:///iterator-members.rils".to_owned();
    let (connection, _client) = Connection::memory();
    let mut documents = HashMap::new();
    documents.insert(
        uri.clone(),
        Document {
            version: None,
            editor: Default::default(),
            source_id: SourceId::new(1),
            text: text.into(),
            analysis: rils_frontend::analysis::analyze_with_source_id(
                text,
                SourceId::new(1),
                &HashMap::new(),
            )
            .map(std::sync::Arc::new),
        },
    );
    let server = Server {
        connection,
        documents,
        workspace_documents: HashSet::new(),
        project_paths: Default::default(),
        hosts: HostContexts::default(),
        projects: Vec::new(),
        compilation: CompilationSession::default(),
        next_source_id: 2,
    };
    let items = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 1, "character": 9 }
        }))
        .unwrap();
    assert!(
        items.as_array().is_some_and(|items| {
            items.iter().any(|item| completion_named(item, "next"))
                && items.iter().any(|item| completion_named(item, "count"))
                && items
                    .iter()
                    .any(|item| completion_named(item, "collect_vec"))
                && items.iter().any(|item| completion_named(item, "take"))
                && items.iter().any(|item| completion_named(item, "rev"))
                && items.iter().any(|item| completion_named(item, "map"))
                && items.iter().any(|item| completion_named(item, "filter"))
                && items.iter().any(|item| completion_named(item, "fold"))
                && items.iter().any(|item| completion_named(item, "any"))
                && items.iter().any(|item| completion_named(item, "enumerate"))
        }),
        "{items}"
    );
}

#[test]
fn completes_iterator_defaults_for_custom_iterator_implementations() {
    let text = r#"struct Counter { value: i32 }
impl Iterator for Counter {
    type Item = i32;
    fn next(&mut self) -> Option<i32> { None }
}
let iterator = Counter { value: 0 };
iterator."#;
    let uri = "file:///custom-iterator-members.rils".to_owned();
    let (connection, _client) = Connection::memory();
    let mut documents = HashMap::new();
    documents.insert(
        uri.clone(),
        Document {
            version: None,
            editor: Default::default(),
            source_id: SourceId::new(1),
            text: text.into(),
            analysis: rils_frontend::analysis::analyze_with_source_id(
                text,
                SourceId::new(1),
                &HashMap::new(),
            )
            .map(std::sync::Arc::new),
        },
    );
    let server = Server {
        connection,
        documents,
        workspace_documents: HashSet::new(),
        project_paths: Default::default(),
        hosts: HostContexts::default(),
        projects: Vec::new(),
        compilation: CompilationSession::default(),
        next_source_id: 2,
    };
    let items = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 6, "character": 9 }
        }))
        .unwrap();
    assert!(
        items.as_array().is_some_and(|items| {
            items.iter().any(|item| completion_named(item, "map"))
                && items.iter().any(|item| completion_named(item, "fold"))
                && items.iter().any(|item| completion_named(item, "position"))
        }),
        "{items}"
    );
}

#[test]
fn completes_project_modules_public_items_and_crate_aliases() {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "rils-analyzer-project-test-{}-{unique}",
        std::process::id()
    ));
    let scripts = root.join("Assets/Res/rils-script");
    fs::create_dir_all(&scripts).unwrap();
    fs::write(
        root.join("rils.toml"),
        "[project]\nname = \"unity_game\"\nsrc = \"Assets/Res/rils-script\"\n",
    )
    .unwrap();
    fs::write(
        scripts.join("math.rils"),
        "pub fn add(left: i32, right: i32) -> i32 { left + right }\n\
         pub struct Sum { value: i32 }\n\
         pub fn sum(left: i32, right: i32) -> Sum { Sum { value: left + right } }\n\
         fn hidden() {}",
    )
    .unwrap();
    fs::write(
        scripts.join("other.rils"),
        "pub fn sub(left: i32, right: i32) -> i32 { left - right }",
    )
    .unwrap();
    let entry = scripts.join("main.rils");
    let text = "use crate::math as math;\nfn main() { math::add(1, 2); }\nmod math;\nmod other;";
    fs::write(&entry, text).unwrap();
    let project = Project::from_file(root.join("rils.toml")).unwrap();
    let (connection, _client) = Connection::memory();
    let mut server = Server {
        connection,
        documents: HashMap::new(),
        workspace_documents: HashSet::new(),
        project_paths: Default::default(),
        hosts: HostContexts::default(),
        projects: vec![project],
        compilation: CompilationSession::default(),
        next_source_id: 1,
    };
    server.load_workspace().unwrap();
    let project_id = server
        .compilation
        .project_id(&project_session_name(&server.projects[0]))
        .unwrap();
    let project_analysis = server
        .compilation
        .project_analysis(project_id, server.host_for_project(&server.projects[0]))
        .expect("workspace reanalysis must cache the complete project analysis");
    assert!(
        project_analysis
            .def_map
            .definitions()
            .any(|definition| definition.name == "add")
    );
    let uri = path_to_file_uri(&entry);
    let completion = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 1, "character": 19 }
        }))
        .unwrap();
    assert!(
        completion.as_array().is_some_and(|items| {
            items.iter().any(|item| completion_named(item, "add"))
                && !items.iter().any(|item| completion_named(item, "hidden"))
        }),
        "{completion}"
    );
    let definition = server
        .definition(
            &json!({
                "textDocument": { "uri": uri },
                "position": { "line": 1, "character": 20 }
            }),
            true,
        )
        .unwrap();
    let expected_uri = path_to_file_uri(&scripts.join("math.rils"));
    assert_eq!(definition["uri"].as_str(), Some(expected_uri.as_str()));

    let type_import =
        "use crate::math::Sum;\nlet total: Sum = Sum { value: 3 };\nmod math;\nmod other;";
    server
        .update_document(uri.clone(), type_import.into())
        .unwrap();
    for (line, character) in [(0, 18), (1, 11)] {
        let hover = server
            .hover(&json!({
                "textDocument": { "uri": uri },
                "position": { "line": line, "character": character }
            }))
            .unwrap();
        assert_eq!(
            hover["contents"]["value"].as_str(),
            Some("```rils\ncrate::math\n```\n\n```rils\npub struct Sum {\n    value: i32,\n}\n```")
        );
    }

    let typed_import = "use crate::math::{sum};\nfn main() { let total = sum(1, 2); total.value; }\nmod math;\nmod other;";
    server
        .update_document(uri.clone(), typed_import.into())
        .unwrap();
    let hover = server
        .hover(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 1, "character": 26 }
        }))
        .unwrap();
    assert_eq!(
        hover["contents"]["value"].as_str(),
        Some("```rils\ncrate::math\n```\n\n```rils\npub fn sum(left: i32, right: i32) -> Sum\n```")
    );
    let use_hover = server
        .hover(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 0, "character": 19 }
        }))
        .unwrap();
    assert_eq!(use_hover["contents"], hover["contents"]);
    let hints = server
        .inlay_hints(
            &json!({
                "textDocument": { "uri": uri },
                "range": {
                    "start": { "line": 0, "character": 0 },
                    "end": { "line": 1, "character": 50 }
                }
            }),
            true,
        )
        .unwrap();
    assert!(hints.as_array().is_some_and(|hints| {
        hints.iter().any(|hint| {
            hint_text(hint) == ": Sum" && hint["label"][1]["location"]["uri"] == expected_uri
        })
    }));
    let field_hover = server
        .hover(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 1, "character": 42 }
        }))
        .unwrap();
    assert_eq!(
        field_hover["contents"]["value"].as_str(),
        Some("```rils\ncrate::math::Sum\n```\n\n```rils\nvalue: i32\n```")
    );
    let field_definition = server
        .definition(
            &json!({
                "textDocument": { "uri": uri },
                "position": { "line": 1, "character": 42 }
            }),
            true,
        )
        .unwrap();
    assert_eq!(
        field_definition["uri"].as_str(),
        Some(expected_uri.as_str())
    );
    let literal_field_hover = server
        .hover(&json!({
            "textDocument": { "uri": expected_uri },
            "position": { "line": 2, "character": 50 }
        }))
        .unwrap();
    assert_eq!(literal_field_hover["contents"], field_hover["contents"]);
    let literal_field_definition = server
        .definition(
            &json!({
                "textDocument": { "uri": expected_uri },
                "position": { "line": 2, "character": 50 }
            }),
            true,
        )
        .unwrap();
    assert_eq!(
        literal_field_definition["uri"].as_str(),
        Some(expected_uri.as_str())
    );

    let multiple_globs = "use crate::other::*;\nuse crate::math::*;\nfn main() { add(1, 2); }\nmod math;\nmod other;";
    server
        .update_document(uri.clone(), multiple_globs.into())
        .unwrap();
    let definition = server
        .definition(
            &json!({
                "textDocument": { "uri": uri },
                "position": { "line": 2, "character": 13 }
            }),
            true,
        )
        .unwrap();
    assert_eq!(definition["uri"].as_str(), Some(expected_uri.as_str()));
    let references = server
        .references(&json!({
            "textDocument": { "uri": expected_uri },
            "position": { "line": 0, "character": 8 },
            "context": { "includeDeclaration": true }
        }))
        .unwrap();
    assert_eq!(references.as_array().map(Vec::len), Some(2));

    let source_id = server.documents[&uri].source_id;
    let grouped = "use crate::math::{a";
    server.documents.insert(
        uri.clone(),
        Document {
            version: None,
            editor: Default::default(),
            source_id,
            text: grouped.into(),
            analysis: rils_frontend::analysis::analyze_with_source_id(
                grouped,
                source_id,
                &server.hosts.loose.signatures(),
            )
            .map(std::sync::Arc::new),
        },
    );
    let completion = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 0, "character": grouped.len() }
        }))
        .unwrap();
    assert!(completion.as_array().is_some_and(|items| {
        items.iter().any(|item| completion_named(item, "add"))
            && !items.iter().any(|item| completion_named(item, "hidden"))
    }));

    let grouped_valid = "use crate::math::{add};\nfn main() { add(1, 2); }";
    server.documents.insert(
        uri.clone(),
        Document {
            version: None,
            editor: Default::default(),
            source_id,
            text: grouped_valid.into(),
            analysis: rils_frontend::analysis::analyze_with_source_id(
                grouped_valid,
                source_id,
                &server.hosts.loose.signatures(),
            )
            .map(std::sync::Arc::new),
        },
    );
    let definition = server
        .definition(
            &json!({
                "textDocument": { "uri": uri },
                "position": { "line": 1, "character": 13 }
            }),
            true,
        )
        .unwrap();
    assert_eq!(definition["uri"].as_str(), Some(expected_uri.as_str()));

    let glob = "use crate::math::*;\nfn main() { add(1, 2); }\nmod math;\nmod other;";
    server.update_document(uri.clone(), glob.into()).unwrap();
    let glob_analysis = server.documents[&uri].analysis.as_ref().unwrap();
    assert!(
        !glob_analysis
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message.contains("undefined name `add`"))
    );
    let definition = server
        .definition(
            &json!({
                "textDocument": { "uri": uri },
                "position": { "line": 1, "character": 13 }
            }),
            true,
        )
        .unwrap();
    assert_eq!(definition["uri"].as_str(), Some(expected_uri.as_str()));

    let broken_glob = "use crate::math::*;\nfn main() { missing(1, 2); }\nmod math;\nmod other;";
    server
        .update_document(uri.clone(), broken_glob.into())
        .unwrap();
    let broken_analysis = server.documents[&uri].analysis.as_ref().unwrap();
    assert!(
        broken_analysis
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message.contains("undefined name `missing`"))
    );

    let grouped_alias = "use crate::{math as m};\nfn main() { m::a }";
    server.documents.insert(
        uri.clone(),
        Document {
            version: None,
            editor: Default::default(),
            source_id,
            text: grouped_alias.into(),
            analysis: rils_frontend::analysis::analyze_with_source_id(
                grouped_alias,
                source_id,
                &server.hosts.loose.signatures(),
            )
            .map(std::sync::Arc::new),
        },
    );
    let completion = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 1, "character": 16 }
        }))
        .unwrap();
    assert!(
        completion
            .as_array()
            .is_some_and(|items| items.iter().any(|item| completion_named(item, "add")))
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn project_exports_are_scoped_to_their_own_project() {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "rils-analyzer-export-scope-{}-{unique}",
        std::process::id()
    ));
    let first_root = root.join("first");
    let second_root = root.join("second");
    for (project_root, name, function) in [
        (&first_root, "first", "first_only"),
        (&second_root, "second", "second_only"),
    ] {
        fs::create_dir_all(project_root.join("src")).unwrap();
        fs::write(
            project_root.join("rils.toml"),
            format!("[project]\nname = \"{name}\"\nsrc = \"src\"\n"),
        )
        .unwrap();
        fs::write(
            project_root.join("src/main.rils"),
            format!("pub fn {function}() {{}}"),
        )
        .unwrap();
    }
    let first = Project::from_file(first_root.join("rils.toml")).unwrap();
    let second = Project::from_file(second_root.join("rils.toml")).unwrap();
    let (connection, _client) = Connection::memory();
    let mut server = Server {
        connection,
        documents: HashMap::new(),
        workspace_documents: HashSet::new(),
        project_paths: Default::default(),
        hosts: HostContexts::default(),
        projects: vec![first, second],
        compilation: CompilationSession::default(),
        next_source_id: 1,
    };
    server.load_workspace().unwrap();
    let first_exports = server
        .project_snapshot(&server.projects[0])
        .unwrap()
        .exports();
    let second_exports = server
        .project_snapshot(&server.projects[1])
        .unwrap()
        .exports();
    assert!(
        first_exports
            .get("")
            .is_some_and(|items| items.iter().any(|item| item.name == "first_only"))
    );
    assert!(
        !first_exports
            .values()
            .flatten()
            .any(|item| item.name == "second_only")
    );
    assert!(
        second_exports
            .get("")
            .is_some_and(|items| items.iter().any(|item| item.name == "second_only"))
    );
    assert!(
        !second_exports
            .values()
            .flatten()
            .any(|item| item.name == "first_only")
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn enum_variant_paths_go_to_variant_declarations() {
    let text = "enum Priority {\n    Low,\n    High,\n}\nlet priority = Priority::High;\nmatch priority {\n    Priority::Low => 1,\n    Priority::High => 2,\n}";
    let uri = "file:///enum-variant.rils".to_owned();
    let server = test_server(&uri, text, HostContract::new());

    let definition = server
        .definition(
            &json!({
                "textDocument": { "uri": uri },
                "position": { "line": 4, "character": 26 }
            }),
            true,
        )
        .unwrap();

    assert_eq!(definition["uri"].as_str(), Some(uri.as_str()));
    assert_eq!(
        definition["range"],
        json!({
            "start": { "line": 2, "character": 4 },
            "end": { "line": 2, "character": 8 }
        })
    );

    let pattern_type_hover = server
        .hover(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 6, "character": 6 }
        }))
        .unwrap();
    assert_eq!(
        pattern_type_hover["contents"]["value"].as_str(),
        Some("```rils\ncrate\n```\n\n```rils\nenum Priority {\n    Low,\n    High,\n}\n```")
    );
    let pattern_type_definition = server
        .definition(
            &json!({
                "textDocument": { "uri": uri },
                "position": { "line": 6, "character": 6 }
            }),
            true,
        )
        .unwrap();
    assert_eq!(pattern_type_definition["uri"].as_str(), Some(uri.as_str()));
    assert_eq!(
        pattern_type_definition["range"],
        json!({
            "start": { "line": 0, "character": 5 },
            "end": { "line": 0, "character": 13 }
        })
    );
    let variant_hover = server
        .hover(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 6, "character": 16 }
        }))
        .unwrap();
    assert_eq!(
        variant_hover["contents"]["value"].as_str(),
        Some("```rils\nPriority\n```\n\n```rils\nPriority::Low\n```")
    );
}

#[test]
fn task_board_fields_keep_types_and_definitions_in_members_and_literals() {
    let repository = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(std::path::Path::parent)
        .unwrap();
    let examples = repository.join("examples");
    let kanban = repository.join("examples/task_board/src/kanban.rils");
    let uri = path_to_file_uri(&kanban);
    let (connection, _client) = Connection::memory();
    let mut server = Server {
        connection,
        documents: HashMap::new(),
        workspace_documents: HashSet::new(),
        project_paths: Default::default(),
        hosts: HostContexts::default(),
        projects: workspace_projects(&examples).unwrap(),
        compilation: CompilationSession::default(),
        next_source_id: 1,
    };
    server.load_workspace().unwrap();
    let document_count = server.documents.len();
    let vscode_uri = uri.replace("kanban.rils", "%6Banban.rils");
    let open_text = fs::read_to_string(&kanban).unwrap();
    server
        .update_document(vscode_uri.clone(), open_text)
        .unwrap();
    assert_eq!(server.documents.len(), document_count);
    assert!(analysis(&server.documents[&uri]).is_some_and(|analysis| {
        analysis.symbols.iter().any(|symbol| {
            symbol.name == "Vec" && symbol.kind == rils_frontend::analysis::SymbolKind::Type
        })
    }));

    let hints = server
        .inlay_hints(&json!({ "textDocument": { "uri": vscode_uri } }), true)
        .unwrap();
    assert!(
        hints
            .as_array()
            .is_some_and(|hints| hints.iter().any(|hint| {
                hint_text(hint) == ": &mut Vec<Task>"
                    && hint["position"] == json!({ "line": 18, "character": 17 })
            }))
    );
    assert!(
        hints
            .as_array()
            .is_some_and(|hints| hints.iter().any(|hint| {
                hint_text(hint) == ": Task"
                    && hint["position"] == json!({ "line": 27, "character": 16 })
            }))
    );

    let board_hover = server
        .hover(&json!({
            "textDocument": { "uri": vscode_uri },
            "position": { "line": 2, "character": 12 }
        }))
        .unwrap();
    assert_eq!(
        board_hover["contents"]["value"].as_str(),
        Some(
            "```rils\ncrate::kanban\n```\n\n```rils\npub struct Board {\n    tasks: Vec<Task>,\n}\n```"
        )
    );

    for (line, character, expected) in [(18, 31, "Vec<Task>"), (37, 13, "i32")] {
        let hover = server
            .hover(&json!({
                "textDocument": { "uri": vscode_uri },
                "position": { "line": line, "character": character }
            }))
            .unwrap();
        assert_eq!(
            hover["contents"]["value"].as_str(),
            Some(
                format!(
                    "```rils\ncrate::kanban::{}\n```\n\n```rils\n{}: {expected}\n```",
                    if line == 18 { "Board" } else { "Summary" },
                    if line == 18 {
                        "tasks"
                    } else {
                        "pub(crate) active"
                    },
                )
                .as_str()
            )
        );
        let definition = server
            .definition(
                &json!({
                    "textDocument": { "uri": vscode_uri },
                    "position": { "line": line, "character": character }
                }),
                true,
            )
            .unwrap();
        assert_eq!(definition["uri"].as_str(), Some(uri.as_str()));
    }

    let explicit_iterator = server.documents[&uri].text.replace(
        "for task in self.tasks {",
        "for task in self.tasks.into_iter() {",
    );
    server
        .update_document(vscode_uri.clone(), explicit_iterator)
        .unwrap();
    let hints = server
        .inlay_hints(&json!({ "textDocument": { "uri": vscode_uri } }), true)
        .unwrap();
    assert!(
        hints
            .as_array()
            .is_some_and(|hints| hints.iter().any(|hint| {
                hint_text(hint) == ": Task"
                    && hint["position"] == json!({ "line": 27, "character": 16 })
            }))
    );
    let hover = server
        .hover(&json!({
            "textDocument": { "uri": vscode_uri },
            "position": { "line": 27, "character": 35 }
        }))
        .unwrap();
    let value = hover["contents"]["value"].as_str().unwrap();
    assert!(
        value.contains("impl<T> IntoIterator for Vec<T>")
            && value.contains("fn into_iter(self)")
            && value.contains("T = domain::Task")
            && value.contains("<Self as IntoIterator>::IntoIter = Iter<Task>"),
        "{value}"
    );
}

#[test]
fn task_board_project_resolves_definitions_across_modules() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .unwrap();
    let examples = repository.join("examples");
    let main = examples.join("task_board/src/main.rils");
    let uri = path_to_file_uri(&main);
    let (connection, _client) = Connection::memory();
    let mut server = Server {
        connection,
        documents: HashMap::new(),
        workspace_documents: HashSet::new(),
        project_paths: Default::default(),
        hosts: HostContexts::default(),
        projects: workspace_projects(&examples).unwrap(),
        compilation: CompilationSession::default(),
        next_source_id: 1,
    };
    server.load_workspace().unwrap();
    let text = server.documents[&uri].text.clone();
    let offset = text.find("high_task").expect("cross-module function use");
    let [line, character] = position(&text, offset);
    let definition = server
        .definition(
            &json!({
                "textDocument": { "uri": uri },
                "position": { "line": line, "character": character }
            }),
            true,
        )
        .unwrap();
    assert_eq!(
        definition["uri"].as_str(),
        Some(path_to_file_uri(&examples.join("task_board/src/domain.rils")).as_str())
    );
}

#[test]
fn bundled_examples_have_no_analyzer_errors() {
    let repository = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(std::path::Path::parent)
        .unwrap();
    let examples = repository.join("examples");
    let (connection, _client) = Connection::memory();
    let mut server = Server {
        connection,
        documents: HashMap::new(),
        workspace_documents: HashSet::new(),
        project_paths: Default::default(),
        hosts: HostContexts::default(),
        projects: workspace_projects(&examples).unwrap(),
        compilation: CompilationSession::default(),
        next_source_id: 1,
    };
    let expected = server
        .projects
        .iter()
        .flat_map(|project| project.all_source_files())
        .map(path_to_file_uri)
        .collect::<HashSet<_>>();

    server.load_workspace().unwrap();

    assert_eq!(server.workspace_documents, expected);
    let errors = server
        .documents
        .iter()
        .flat_map(|(uri, document)| {
            diagnostics(&document.text, &document.analysis)
                .into_iter()
                .filter(|diagnostic| diagnostic["severity"] == 1)
                .map(move |diagnostic| format!("{uri}: {}", diagnostic["message"]))
        })
        .collect::<Vec<_>>();
    assert!(
        errors.is_empty(),
        "Analyzer errors in bundled examples:\n{errors:#?}"
    );
}

#[test]
fn workspace_rils_scripts_project_has_no_analyzer_diagnostics() {
    let repository = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(std::path::Path::parent)
        .unwrap();
    let scripts_dir = repository.join("tools/rils-scripts");
    let (connection, _client) = Connection::memory();
    let mut server = Server {
        connection,
        documents: HashMap::new(),
        workspace_documents: HashSet::new(),
        project_paths: Default::default(),
        hosts: HostContexts::default(),
        projects: workspace_projects(&scripts_dir).unwrap(),
        compilation: CompilationSession::default(),
        next_source_id: 1,
    };

    server.load_workspace().unwrap();
    assert!(
        !server.workspace_documents.is_empty(),
        "expected tools/rils-scripts workspace documents to load"
    );

    let all_diags = server
        .documents
        .iter()
        .flat_map(|(uri, document)| {
            diagnostics(&document.text, &document.analysis)
                .into_iter()
                .map(move |diagnostic| {
                    format!(
                        "{uri} (severity={}): {}",
                        diagnostic["severity"], diagnostic["message"]
                    )
                })
        })
        .collect::<Vec<_>>();
    assert!(
        all_diags.is_empty(),
        "Analyzer diagnostics in tools/rils-scripts:\n{all_diags:#?}"
    );
}

#[test]
fn hover_formats_dependency_methods_crates_and_parameters_cleanly() {
    let repository = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(std::path::Path::parent)
        .unwrap();
    let scripts_dir = repository.join("tools/rils-scripts");
    let (connection, _client) = Connection::memory();
    let mut server = Server {
        connection,
        documents: HashMap::new(),
        workspace_documents: HashSet::new(),
        project_paths: Default::default(),
        hosts: HostContexts::default(),
        projects: workspace_projects(&scripts_dir).unwrap(),
        compilation: CompilationSession::default(),
        next_source_id: 1,
    };
    server.load_workspace().unwrap();

    let uri = server
        .documents
        .keys()
        .find(|uri| uri.ends_with("/generate_test_suites.rils"))
        .expect("generate_test_suites.rils loaded in workspace")
        .clone();
    let text = server.documents[&uri].text.clone();
    // Ensure hover preparation runs as it does for an open document.
    server
        .open_document(uri.clone(), text.clone(), Some(1))
        .expect("open generate_test_suites.rils");

    let hover_at = |needle: &str, extra: usize| -> String {
        let offset = text
            .find(needle)
            .unwrap_or_else(|| panic!("missing `{needle}` in generate_test_suites.rils"))
            + extra;
        let [line, character] = position(&text, offset);
        let response = server
            .hover(&json!({
                "textDocument": { "uri": uri },
                "position": { "line": line, "character": character },
            }))
            .expect("hover request");
        response["contents"]["value"]
            .as_str()
            .unwrap_or_else(|| panic!("expected hover markdown at `{needle}`, got {response}"))
            .to_owned()
    };

    // 1. Method on an external dependency type must not be prefixed with `crate::`.
    let method_hover = hover_at("manifest.get_str(", "manifest.".len() + 2);
    assert!(
        method_hover.starts_with("```rils\ntoml::dom::TomlDoc\n```"),
        "expected `toml::dom::TomlDoc` owner without `crate::`, got:\n{method_hover}"
    );
    assert!(
        !method_hover.contains("crate::toml"),
        "unexpected `crate::toml` in method hover:\n{method_hover}"
    );
    assert!(
        method_hover.contains("Look up string field"),
        "expected doc comment on `TomlDoc::get_str`, got:\n{method_hover}"
    );

    // 2. External dependency crate hover shows only the crate identifier itself (plus crate docs).
    let crate_hover = hover_at("toml::parse(", 2);
    assert!(
        crate_hover.starts_with("```rils\ntoml\n```"),
        "expected bare crate ident hover header, got:\n{crate_hover}"
    );
    assert!(
        !crate_hover.contains("module toml"),
        "unexpected `module ` prefix in crate hover:\n{crate_hover}"
    );
    assert!(
        crate_hover.contains("Pure-Rils TOML parser"),
        "expected `//!` crate doc comment on `toml`, got:\n{crate_hover}"
    );
    assert!(
        crate_hover.contains("[`TomlDoc`](file://")
            && crate_hover.contains("dom.rils#L")
            && !crate_hover.contains("[`TomlDoc`] "),
        "expected intra-doc link `[`TomlDoc`]` to resolve to a clickable `file://` link, got:\n{crate_hover}"
    );

    // 3. Function parameter hover omits the leading `parameter ` word (at both def & use).
    let param_def_hover = hover_at("pub fn run(args: &Vec<string>)", "pub fn run(".len() + 1);
    assert_eq!(
        param_def_hover, "```rils\nargs: &Vec<string>\n```",
        "expected parameter def hover without `parameter `, got:\n{param_def_hover}"
    );
    let param_use_hover = hover_at("cli_app().parse(args)", "cli_app().parse(".len() + 1);
    assert_eq!(
        param_use_hover, "```rils\nargs: &Vec<string>\n```",
        "expected parameter use hover without `parameter `, got:\n{param_use_hover}"
    );
}

#[test]
fn loads_binary_host_manifest_from_initialization_options() {
    let mut contract = HostContract::new();
    contract
        .register_function(
            100,
            "unity_engine::math::add",
            FunctionSignature::fixed(vec![Type::I32, Type::I32], Type::I32),
            "unity.math",
        )
        .unwrap();
    let path = std::env::temp_dir().join(format!(
        "rils-analyzer-host-manifest-{}.rilshm",
        std::process::id()
    ));
    fs::write(&path, contract.to_manifest_bytes().unwrap()).unwrap();
    let (connection, _client) = Connection::memory();
    let mut server = Server {
        connection,
        documents: HashMap::new(),
        workspace_documents: HashSet::new(),
        project_paths: Default::default(),
        hosts: HostContexts::default(),
        projects: Vec::new(),
        compilation: CompilationSession::default(),
        next_source_id: 1,
    };
    let result = server.load_host_manifests(&json!({
        "initializationOptions": {
            "hostManifestPaths": [path.to_string_lossy()]
        }
    }));
    fs::remove_file(path).unwrap();
    result.unwrap();
    assert!(
        server
            .hosts
            .loose
            .function("unity_engine::math::add")
            .is_some()
    );
    assert!(
        server
            .hosts
            .loose
            .signatures()
            .contains_key("unity_engine::math::add")
    );
}

#[test]
fn discovers_and_merges_default_manifest_directory() {
    let root = std::env::temp_dir().join(format!(
        "rils-analyzer-project-manifest-{}",
        std::process::id()
    ));
    fs::create_dir_all(root.join(".rils/manifest")).unwrap();
    let mut first = HostContract::new();
    first
        .register_function(
            201,
            "unity::object::is_valid",
            FunctionSignature::fixed(vec![Type::named("HostHandle")], Type::Bool),
            "unity.object",
        )
        .unwrap();
    let mut second = HostContract::new();
    second
        .register_function(
            202,
            "unity::object::instance_id",
            FunctionSignature::fixed(vec![Type::named("HostHandle")], Type::I32),
            "unity.object",
        )
        .unwrap();
    fs::write(
        root.join(".rils/manifest/object.rilshm"),
        first.to_manifest_bytes().unwrap(),
    )
    .unwrap();
    fs::write(
        root.join(".rils/manifest/identity.rilshm"),
        second.to_manifest_bytes().unwrap(),
    )
    .unwrap();
    let (connection, _client) = Connection::memory();
    let mut server = Server {
        connection,
        documents: HashMap::new(),
        workspace_documents: HashSet::new(),
        project_paths: Default::default(),
        hosts: HostContexts::default(),
        projects: vec![Project::from_root(&root).unwrap()],
        compilation: CompilationSession::default(),
        next_source_id: 1,
    };
    server.load_host_manifests(&json!({})).unwrap();
    assert!(
        server
            .host_for_project(&server.projects[0])
            .signatures()
            .contains_key("unity::object::is_valid")
    );
    assert!(
        server
            .host_for_project(&server.projects[0])
            .signatures()
            .contains_key("unity::object::instance_id")
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn parse_errors_remain_diagnostics_not_request_failures() {
    let text = "let =";
    let result = rils_frontend::analysis::analyze(text);
    let document = Document {
        version: None,
        editor: Default::default(),
        source_id: SourceId::UNKNOWN,
        text: text.into(),
        analysis: result.map(std::sync::Arc::new),
    };
    assert!(analysis(&document).is_none());
    assert_eq!(diagnostics(&document.text, &document.analysis).len(), 1);
}

#[test]
fn keeps_last_valid_syntax_separate_from_current_document_results() {
    let uri = "file:///stale-analysis.rils".to_owned();
    let (connection, _client) = Connection::memory();
    let mut server = Server {
        connection,
        documents: HashMap::new(),
        workspace_documents: HashSet::new(),
        project_paths: Default::default(),
        hosts: HostContexts::default(),
        projects: Vec::new(),
        compilation: CompilationSession::default(),
        next_source_id: 1,
    };

    server
        .update_document(uri.clone(), "fn keep() -> i32 { 1 }".into())
        .unwrap();
    server
        .update_document(uri.clone(), "fn keep() -> i32 { 1 }\nlet broken = ;".into())
        .unwrap();

    let document = server.documents.get(&uri).unwrap();
    assert!(
        document
            .analysis
            .as_ref()
            .unwrap_err()
            .to_string()
            .contains("parse error")
    );
    let program = server
        .compilation
        .sources()
        .last_valid_parse(document.source_id)
        .expect("declaration recovery retains the previous syntax");
    assert!(program.statements.iter().any(|statement| matches!(statement, rils_frontend::ast::Stmt::Function { name, .. } if name == "keep")));
}

#[test]
fn publishes_control_flow_diagnostics() {
    let text = "fn value(flag: bool) -> i32 { if flag { 1 } }";
    let result = rils_frontend::analysis::analyze(text);
    let output = diagnostics(text, &result);
    assert_eq!(output.len(), 1);
    assert!(
        output[0]["message"]
            .as_str()
            .is_some_and(|message| message.contains("not all paths return"))
    );
}

#[test]
fn publishes_ownership_diagnostics() {
    let text = "fn invalid() { let value = \"owned\".to_string(); let moved = value; value; }";
    let result = rils_frontend::analysis::analyze(text);
    let output = diagnostics(text, &result);
    assert_eq!(output.len(), 1);
    assert!(
        output[0]["message"]
            .as_str()
            .is_some_and(|message| message.contains("use of moved value"))
    );
}

#[test]
fn publishes_warnings_with_lsp_warning_severity() {
    let text = "fn value() -> i32 { return 1; 2 }";
    let result = rils_frontend::analysis::analyze(text);
    let output = diagnostics(text, &result);
    assert!(output.iter().any(|diagnostic| {
        diagnostic["message"] == "unreachable statement" && diagnostic["severity"] == 2
    }));
}

#[test]
fn publishes_static_type_diagnostics() {
    let text = "fn value(input: i32) -> i32 { input } value(\"wrong\")";
    let result = rils_frontend::analysis::analyze(text);
    let output = diagnostics(text, &result);
    assert!(output.iter().any(|diagnostic| {
        diagnostic["message"]
            .as_str()
            .is_some_and(|message| message.contains("argument expects `i32`"))
            && diagnostic["severity"] == 1
    }));
}

#[test]
fn file_uris_round_trip_for_workspace_indexing() {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("examples")
        .join("hello.rils");
    let uri = path_to_file_uri(&path);
    let decoded = file_uri_to_path(&uri).unwrap();
    assert_eq!(
        decoded.canonicalize().unwrap(),
        path.canonicalize().unwrap()
    );
}

#[test]
fn completes_str_and_string_members_and_format_macro() {
    let text = include_str!("../fixtures/str_and_string_completion.rils");
    let uri = "file:///str-and-string-completion.rils".to_owned();
    let server = test_server(&uri, text, HostContract::new());

    // Hover on `&str` literal binding and `format!` owned `string` binding
    let slice_hover = server
        .hover(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 0, "character": 5 }
        }))
        .unwrap();
    assert!(
        slice_hover["contents"]["value"]
            .as_str()
            .is_some_and(|value| value.contains("&str")),
        "{slice_hover}"
    );
    let owned_hover = server
        .hover(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 1, "character": 5 }
        }))
        .unwrap();
    assert!(
        owned_hover["contents"]["value"]
            .as_str()
            .is_some_and(|value| value.contains("string")),
        "{owned_hover}"
    );

    // `&str` completion offers `str` methods (e.g. `trim`, `split_once`, `to_string`)
    let slice_items = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 2, "character": 6 }
        }))
        .unwrap();
    let slice_arr = slice_items.as_array().unwrap();
    for expected in ["trim", "split_once", "to_string", "strip_prefix", "len"] {
        assert!(
            slice_arr
                .iter()
                .any(|item| completion_named(item, expected)),
            "missing `{expected}` on &str: {slice_items}"
        );
    }

    // Owned `string` completion offers BOTH `string` inherent methods AND deref `str` methods
    let owned_items = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 3, "character": 6 }
        }))
        .unwrap();
    let owned_arr = owned_items.as_array().unwrap();
    for expected in [
        "push",
        "push_str",
        "as_str",
        "clear",
        "trim",
        "split_once",
        "len",
    ] {
        assert!(
            owned_arr
                .iter()
                .any(|item| completion_named(item, expected)),
            "missing `{expected}` on string: {owned_items}"
        );
    }
}

#[test]
fn completes_and_provides_signature_help_for_borrowed_numeric_and_host_receivers() {
    let mut host = HostContract::new();
    host.register_type("Entity", None::<&str>, HostTypeTransport::HostHandle)
        .unwrap();
    host.register_function_with_options_and_receiver(
        1,
        "Entity::heal",
        FunctionSignature::fixed(
            vec![
                Type::named("Entity"),
                Type::Integer(rils_frontend::IntegerType::I32),
            ],
            Type::Unit,
        ),
        "world",
        HostCallKind::Direct,
        HostThreadAffinity::MainThread,
        Some(HostReceiver::RefMut),
    )
    .unwrap();

    let text = concat!(
        "fn probe(ri: &i32, rf: &mut f64, rh: &mut Entity) {\n",
        "    let _ = ri.abs();\n",
        "    let _ = rf.abs();\n",
        "    rh.heal(1);\n",
        "    let _ = ri.checked_add(1);\n",
        "    let _ = rf.clamp(0.0, 1.0);\n",
        "}\n",
    );
    let uri = "file:///borrowed-receivers.rils".to_owned();
    let server = test_server(&uri, text, host);

    let int_items = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 1, "character": 15 }
        }))
        .unwrap();
    for expected in ["checked_add", "wrapping_add", "to_f64", "abs"] {
        assert!(
            int_items
                .as_array()
                .unwrap()
                .iter()
                .any(|item| completion_named(item, expected)),
            "missing `{expected}` on &i32: {int_items}"
        );
    }

    let float_items = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 2, "character": 15 }
        }))
        .unwrap();
    for expected in ["abs", "sqrt", "to_f32", "to_f64", "to_bits", "clamp"] {
        assert!(
            float_items
                .as_array()
                .unwrap()
                .iter()
                .any(|item| completion_named(item, expected)),
            "missing `{expected}` on &mut f64: {float_items}"
        );
    }

    let host_items = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 3, "character": 7 }
        }))
        .unwrap();
    let heal = host_items
        .as_array()
        .unwrap()
        .iter()
        .find(|item| completion_named(item, "heal"))
        .unwrap_or_else(|| panic!("missing `heal` on &mut Entity: {host_items}"));
    let doc = heal["documentation"]["value"].as_str().unwrap_or_default();
    assert!(
        doc.contains("\n\n") && !doc.contains("\\n\\n"),
        "expected real paragraph break in host method doc, got: {doc:?}"
    );

    let int_sig = server
        .signature_help(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 4, "character": 27 }
        }))
        .unwrap();
    assert!(
        int_sig["signatures"][0]["label"]
            .as_str()
            .is_some_and(|label| label.contains("checked_add") && label.contains("i32")),
        "unexpected &i32 signature help: {int_sig}"
    );

    let float_sig = server
        .signature_help(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 5, "character": 21 }
        }))
        .unwrap();
    assert!(
        float_sig["signatures"][0]["label"]
            .as_str()
            .is_some_and(|label| label.contains("clamp") && label.contains("f64")),
        "unexpected &mut f64 signature help: {float_sig}"
    );
}

#[test]
fn completes_and_provides_signature_help_for_boxed_deref_receivers() {
    let text = concat!(
        "struct Counter { value: i32 }\n",
        "impl Counter {\n",
        "    fn bump(&mut self, delta: i32) { self.value = self.value + delta; }\n",
        "}\n",
        "fn probe(mut bc: Box<Counter>, mut bv: Box<Vec<i32>>, bs: Box<string>) {\n",
        "    bc.bump(1);\n",
        "    let _ = bc.value;\n",
        "    bv.push(42);\n",
        "    let _ = bs.len();\n",
        "}\n",
    );
    let uri = "file:///boxed-deref.rils".to_owned();
    let server = test_server(&uri, text, HostContract::new());

    // Box<Counter>: completes Box::into_inner, Counter::bump, and Counter::value
    let bc_items = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 5, "character": 7 }
        }))
        .unwrap();
    for expected in ["into_inner", "deref", "deref_mut", "bump", "value"] {
        assert!(
            bc_items
                .as_array()
                .unwrap()
                .iter()
                .any(|item| completion_named(item, expected)),
            "missing `{expected}` on Box<Counter>: {bc_items}"
        );
    }

    // Box<Vec<i32>>: completes Vec::push & Vec::len alongside Box::into_inner, and does not
    // suggest owned Vec::into_iter
    let bv_items = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 7, "character": 7 }
        }))
        .unwrap();
    for expected in ["into_inner", "push", "len", "iter"] {
        assert!(
            bv_items
                .as_array()
                .unwrap()
                .iter()
                .any(|item| completion_named(item, expected)),
            "missing `{expected}` on Box<Vec<i32>>: {bv_items}"
        );
    }
    assert!(
        !bv_items
            .as_array()
            .unwrap()
            .iter()
            .any(|item| completion_named(item, "into_iter")),
        "Box<Vec<i32>> should not complete owned Vec::into_iter: {bv_items}"
    );

    // Box<string>: completes str::len
    let bs_items = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 8, "character": 15 }
        }))
        .unwrap();
    for expected in ["into_inner", "len", "trim"] {
        assert!(
            bs_items
                .as_array()
                .unwrap()
                .iter()
                .any(|item| completion_named(item, expected)),
            "missing `{expected}` on Box<string>: {bs_items}"
        );
    }

    // Signature help on bv.push(42)
    let push_sig = server
        .signature_help(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 7, "character": 12 }
        }))
        .unwrap();
    assert!(
        push_sig["signatures"][0]["label"]
            .as_str()
            .is_some_and(|label| label.contains("push") && label.contains("i32")),
        "unexpected Box<Vec<i32>>::push signature help: {push_sig}"
    );
}

#[test]
fn provides_macro_signature_help_documentation_and_complete_keywords() {
    let text = concat!(
        "macro add_one {\n",
        "    ($x:expr) => { $x + 1 }\n",
        "}\n",
        "fn demo(v: i32) -> string {\n",
        "    println!(\"{}\", v);\n",
        "    assert!(v > 0, \"positive\");\n",
        "    let _ = add_one!(v);\n",
        "    format!(\"v = {}\", v)\n",
        "}\n",
    );
    let uri = "file:///macros-and-keywords.rils".to_owned();
    let server = test_server(&uri, text, HostContract::new());

    // Built-in `format!` signature help on 2nd argument (`v`)
    let format_pos = position(
        text,
        text.find("format!(\"v = {}\", ").unwrap() + "format!(\"v = {}\", ".len(),
    );
    let format_sig = server
        .signature_help(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": format_pos[0], "character": format_pos[1] }
        }))
        .unwrap();
    assert_eq!(format_sig["activeParameter"], 1, "{format_sig}");
    assert!(
        format_sig["signatures"][0]["label"]
            .as_str()
            .is_some_and(|label| label.contains("format!") && label.contains("-> string")),
        "{format_sig}"
    );
    assert!(
        format_sig["signatures"][0]["documentation"]["value"]
            .as_str()
            .is_some_and(|doc| !doc.is_empty()),
        "{format_sig}"
    );

    // Built-in `assert!` signature help on 2nd argument
    let assert_pos = position(
        text,
        text.find("assert!(v > 0, ").unwrap() + "assert!(v > 0, ".len(),
    );
    let assert_sig = server
        .signature_help(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": assert_pos[0], "character": assert_pos[1] }
        }))
        .unwrap();
    assert_eq!(assert_sig["activeParameter"], 1, "{assert_sig}");
    assert!(
        assert_sig["signatures"][0]["label"]
            .as_str()
            .is_some_and(|label| label.contains("assert!") && label.contains("condition: bool")),
        "{assert_sig}"
    );

    // User-defined macro `add_one!` signature help
    let user_pos = position(text, text.find("add_one!(").unwrap() + "add_one!(".len());
    let user_sig = server
        .signature_help(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": user_pos[0], "character": user_pos[1] }
        }))
        .unwrap();
    assert!(
        user_sig["signatures"][0]["label"]
            .as_str()
            .is_some_and(|label| label.contains("add_one!($x:expr)")),
        "{user_sig}"
    );

    // Unqualified completion includes missing keywords + documented `format!`
    let items = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 0, "character": 0 }
        }))
        .unwrap();
    let arr = items.as_array().unwrap();
    for keyword in ["static", "macro", "true", "false"] {
        assert!(
            arr.iter().any(|item| completion_named(item, keyword)),
            "missing keyword `{keyword}` in unqualified completion: {items}"
        );
    }
    let format_item = arr
        .iter()
        .find(|item| completion_named(item, "format!"))
        .expect("format! macro completion");
    assert!(
        format_item["documentation"]["value"]
            .as_str()
            .is_some_and(|doc| !doc.is_empty()),
        "expected documentation on format! completion: {format_item}"
    );
}

#[test]
fn completes_user_type_inherent_associated_items_after_double_colon() {
    let text = concat!(
        "mod models {\n",
        "    pub struct Counter { pub value: i32 }\n",
        "    impl Counter {\n",
        "        pub fn new(value: i32) -> Counter { Counter { value: value } }\n",
        "        pub fn score(&self) -> i32 { self.value }\n",
        "    }\n",
        "    pub struct Boxed<T> { pub inner: T }\n",
        "    impl<T> Boxed<T> {\n",
        "        pub fn wrap(inner: T) -> Boxed<T> { Boxed { inner: inner } }\n",
        "    }\n",
        "    pub enum Color { Red, Blue }\n",
        "    impl Color {\n",
        "        pub fn default_color() -> Color { Color::Red }\n",
        "        pub fn code(&self) -> i32 { 1 }\n",
        "    }\n",
        "}\n",
        "use models::Counter;\n",
        "fn probe() {\n",
        "    let _ = Counter::new(1);\n",
        "    let _ = models::Boxed::wrap(1);\n",
        "    let _ = models::Color::Red;\n",
        "}\n",
    );
    let uri = "file:///inherent-path-completion.rils".to_owned();
    let server = test_server(&uri, text, HostContract::new());

    let counter_items = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 18, "character": 21 }
        }))
        .unwrap();
    for expected in ["new", "score"] {
        assert!(
            counter_items
                .as_array()
                .unwrap()
                .iter()
                .any(|item| completion_named(item, expected)),
            "missing `Counter::{expected}`: {counter_items}"
        );
    }

    let boxed_items = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 19, "character": 27 }
        }))
        .unwrap();
    assert!(
        boxed_items
            .as_array()
            .unwrap()
            .iter()
            .any(|item| completion_named(item, "wrap")),
        "missing `models::Boxed::wrap`: {boxed_items}"
    );

    let color_items = server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": 20, "character": 27 }
        }))
        .unwrap();
    for expected in ["Red", "Blue", "default_color", "code"] {
        assert!(
            color_items
                .as_array()
                .unwrap()
                .iter()
                .any(|item| completion_named(item, expected)),
            "missing `models::Color::{expected}`: {color_items}"
        );
    }

    // Incomplete `Counter::` right at the cursor also recovers inherent items.
    let incomplete = concat!(
        "struct Counter { value: i32 }\n",
        "impl Counter { fn new(v: i32) -> Counter { Counter { value: v } } }\n",
        "fn probe() { let _ = Counter:: }\n",
    );
    let incomplete_uri = "file:///incomplete-inherent-path.rils".to_owned();
    let incomplete_server = test_server(&incomplete_uri, incomplete, HostContract::new());
    let pos = position(
        incomplete,
        incomplete.find("Counter::").unwrap() + "Counter::".len(),
    );
    let recovered_items = incomplete_server
        .completion(&json!({
            "textDocument": { "uri": incomplete_uri },
            "position": { "line": pos[0], "character": pos[1] }
        }))
        .unwrap();
    assert!(
        recovered_items
            .as_array()
            .unwrap()
            .iter()
            .any(|item| completion_named(item, "new")),
        "missing recovered `Counter::new`: {recovered_items}"
    );
}
