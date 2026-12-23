use super::*;

#[test]
fn checks_format_traits_and_typed_specifiers() {
    let valid = analyze(
        r#"
            #[derive(Debug)] struct State { value: i32 }
            let state = State { value: 7 };
            println!("state={:#?} hex={:#x} exp={:.2e}", state, 15u32, 1.25f64);
            state.value
        "#,
    )
    .unwrap();
    assert!(valid.diagnostics.is_empty(), "{:?}", valid.diagnostics);

    let invalid = analyze(
        r#"
            struct State { value: i32 }
            let state = State { value: 7 };
            println!("{} {:?} {:x} {:e}", state, state, "text", 1i32);
        "#,
    )
    .unwrap();
    let messages = invalid
        .diagnostics
        .iter()
        .map(|diagnostic| diagnostic.message.as_str())
        .collect::<Vec<_>>();
    assert!(
        messages
            .iter()
            .any(|message| message.contains("does not implement `Display`")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|message| message.contains("does not implement `Debug`")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|message| message.contains("requires an integer")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|message| message.contains("requires a float")),
        "{messages:?}"
    );
}

#[test]
fn resolves_local_definitions_and_references() {
    let source = "let value = 42; value";
    let analysis = analyze_with_source_id(source, SourceId::new(7), &HashMap::new()).unwrap();
    assert!(analysis.diagnostics.is_empty());
    let reference = analysis
        .symbols
        .iter()
        .find(|symbol| !symbol.is_definition && symbol.name == "value")
        .unwrap();
    assert_eq!(
        reference.definition_span,
        Some(Span::in_source(SourceId::new(7), 4, 9))
    );
    assert_eq!(
        reference.definition_id,
        Some(SymbolId {
            source: SourceId::new(7),
            local: 1,
        })
    );
}

#[test]
fn exposes_complete_declarations_for_user_symbols() {
    let source = r#"
        struct Pair<T: Clone, U> { first: T, second: U }
        enum Value<T> { Empty, Item(T), Named { value: T } }
        trait Inspect: Default {
            type Output;
            fn inspect(&self) -> Self::Output;
        }
        fn combine<T: Clone>(left: T, right: T) -> T { left }
        Pair;
        combine;
    "#;
    let analysis = analyze(source).unwrap();

    let detail = |name: &str, is_definition: bool| {
        analysis
            .symbols
            .iter()
            .find(|symbol| symbol.name == name && symbol.is_definition == is_definition)
            .and_then(|symbol| symbol.detail.as_deref())
    };
    assert_eq!(
        detail("Pair", true),
        Some("struct Pair<T: Clone, U> {\n    first: T,\n    second: U,\n}")
    );
    assert_eq!(
        detail("Value", true),
        Some("enum Value<T> {\n    Empty,\n    Item(T),\n    Named { value: T },\n}")
    );
    assert_eq!(
        detail("Inspect", true),
        Some(
            "trait Inspect: Default {\n    type Output;\n    fn inspect(&self) -> Self::Output;\n}"
        )
    );
    assert_eq!(
        detail("combine", true),
        Some("fn combine<T: Clone>(left: T, right: T) -> T")
    );
    assert_eq!(detail("Pair", false), detail("Pair", true));
    assert_eq!(detail("combine", false), detail("combine", true));
}

#[test]
fn symbol_ids_distinguish_shadowed_bindings() {
    let source = "let value = 1; { let value = 2; value } value";
    let analysis = analyze_with_source_id(source, SourceId::new(11), &HashMap::new()).unwrap();
    let definitions = analysis
        .symbols
        .iter()
        .filter(|symbol| symbol.is_definition && symbol.name == "value")
        .collect::<Vec<_>>();
    let references = analysis
        .symbols
        .iter()
        .filter(|symbol| !symbol.is_definition && symbol.name == "value")
        .collect::<Vec<_>>();
    assert_eq!(definitions.len(), 2);
    assert_eq!(references.len(), 2);
    assert_ne!(definitions[0].symbol_id, definitions[1].symbol_id);
    assert_eq!(references[0].definition_id, definitions[1].symbol_id);
    assert_eq!(references[1].definition_id, definitions[0].symbol_id);
}

#[test]
fn reports_undefined_names_without_executing() {
    let analysis = analyze("if false { missing }").unwrap();
    assert_eq!(analysis.diagnostics.len(), 1);
    assert!(analysis.diagnostics[0].message.contains("missing"));
}

#[test]
fn exposes_host_function_symbols_with_signatures() {
    let functions = HashMap::from([(
        "unity_engine::math::add".to_owned(),
        FunctionSignature::fixed(vec![Type::I32, Type::I32], Type::I32),
    )]);
    let analysis =
        analyze_with_host_functions("unity_engine::math::add(20, 22)", &functions).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    let symbol = analysis
        .symbols
        .iter()
        .find(|symbol| symbol.name == "add")
        .unwrap();
    assert_eq!(symbol.kind, SymbolKind::Function);
    assert_eq!(
        symbol.inferred_type,
        Some(functions.values().next().unwrap().as_type())
    );
    assert_eq!(
        symbol.detail.as_deref(),
        Some("host fn unity_engine::math::add(i32, i32) -> i32")
    );
}

#[test]
fn pattern_bindings_are_scoped() {
    let analysis = analyze("match Some(1) { Some(value) => value, None => 0 }; value").unwrap();
    assert_eq!(analysis.diagnostics.len(), 1);
    assert!(analysis.diagnostics[0].message.contains("undefined"));
}

#[test]
fn analyzes_builtin_result_patterns_and_try_expressions() {
    let source = r#"
            fn source() -> Result<i32, string> { Ok(42) }
            fn forward() -> Result<i32, string> {
                let value = source()?;
                Ok(value)
            }
            match forward() { Ok(value) => value, Err(_) => 0 }
        "#;
    let analysis = analyze(source).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
}

#[test]
fn analyzes_standard_io_and_fs_paths() {
    let source = r#"
            fn load(path: &str) -> Result<string, std::io::Error> {
                std::fs::read_to_string(path)
            }
            let loaded = std::fs::read_to_string("missing.txt");
        "#;
    let analysis = analyze(source).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    assert!(analysis.inlay_hints.iter().any(|hint| {
        &source[hint.span.start..hint.span.end] == "loaded"
            && hint.label == ": Result<string, std::io::Error>"
    }));
}

#[test]
fn annotated_types_resolve_to_their_declarations() {
    let source = "struct Point { x: i32 }\nfn keep(value: Point) -> Point { value }\nlet p: Point = Point { x: 1 };";
    let analysis = analyze(source).unwrap();
    assert!(analysis.diagnostics.is_empty());
    let definition = analysis
        .symbols
        .iter()
        .find(|symbol| symbol.is_definition && symbol.name == "Point")
        .unwrap()
        .span;
    let references = analysis
        .symbols
        .iter()
        .filter(|symbol| !symbol.is_definition && symbol.name == "Point")
        .collect::<Vec<_>>();
    assert_eq!(references.len(), 4);
    assert!(
        references
            .iter()
            .all(|reference| reference.definition_span == Some(definition))
    );
}

#[test]
fn resolves_ufcs_methods_and_place_expressions() {
    let source = r#"
            trait Value { fn value(&self) -> i32; }
            struct Number { inner: i32 }
            impl Value for Number { fn value(&self) -> i32 { self.inner } }

            let mut number = Number { inner: 1 };
            number.inner = 42;
            let index = 0;
            [number.inner][index];
            Value::value(&number);
            <Number as Value>::value(&number);
        "#;
    let analysis = analyze(source).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );

    let definition = analysis
        .symbols
        .iter()
        .find(|symbol| {
            symbol.is_definition && symbol.kind == SymbolKind::Method && symbol.name == "value"
        })
        .expect("trait method definition");
    let ufcs_references = analysis
        .symbols
        .iter()
        .filter(|symbol| {
            !symbol.is_definition
                && symbol.kind == SymbolKind::Method
                && symbol.name == "value"
                && symbol.definition_span == Some(definition.span)
        })
        .count();
    assert_eq!(ufcs_references, 2);

    assert!(
        analysis
            .symbols
            .iter()
            .any(|symbol| !symbol.is_definition && symbol.name == "index")
    );
}

#[test]
fn classifies_called_members_as_methods_and_other_members_as_fields() {
    let source = r#"
            struct Factory { value: i32 }
            impl Factory {
                fn make(&self) -> i32 { self.value }
                fn replace(&mut self, value: i32) { self.value = value; }
                fn consume(self) -> i32 { self.value }
            }
            let factory = Factory { value: 42 };
            factory.make();
            factory.value;
        "#;
    let analysis = analyze(source).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );

    assert!(analysis.symbols.iter().any(|symbol| {
        !symbol.is_definition && symbol.name == "make" && symbol.kind == SymbolKind::Method
    }));
    let field_definition = analysis
        .symbols
        .iter()
        .find(|symbol| symbol.is_definition && symbol.name == "value")
        .unwrap();
    assert_eq!(field_definition.inferred_type, Some(Type::I32));
    assert_eq!(field_definition.detail.as_deref(), Some("value: i32"));
    let field_uses = analysis
        .symbols
        .iter()
        .filter(|symbol| {
            !symbol.is_definition && symbol.name == "value" && symbol.kind == SymbolKind::Field
        })
        .collect::<Vec<_>>();
    assert_eq!(field_uses.len(), 5);
    for field_use in field_uses {
        assert_eq!(field_use.definition_span, Some(field_definition.span));
        assert_eq!(field_use.definition_id, field_definition.symbol_id);
        assert_eq!(field_use.inferred_type, Some(Type::I32));
        assert_eq!(field_use.detail, field_definition.detail);
    }
}

#[test]
fn describes_type_aliases_with_recursively_expanded_targets() {
    let source = r#"
            struct Wrapper<T> { value: T }
            type ValueBox<T> = Wrapper<T>;
            type IntBox = ValueBox<i32>;
            fn consume(value: IntBox) {}
        "#;
    let analysis = analyze(source).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );

    for expected in [
        "type ValueBox<T> = Wrapper<T>",
        "type ValueBox<i32> = Wrapper<i32>",
        "type IntBox = Wrapper<i32>",
    ] {
        assert!(
            analysis
                .symbols
                .iter()
                .any(|symbol| symbol.detail.as_deref() == Some(expected)),
            "missing {expected:?}: {:?}",
            analysis.symbols
        );
    }
}

#[test]
fn infers_function_let_and_pattern_binding_types() {
    let source = "
            fn answer() { 42 }
            fn identity<T>(input: T) { input }
            fn make_getter() {
                fn get() { 42 }
                get
            }
            let result = answer();
            let copied = identity(result);
            let getter = make_getter();
            let nested = getter();
            let maybe = Some(result);
            match maybe { Some(value) => value, None => 0 }
            struct Point { x: i32 }
            let point = Point { x: 1 };
            match point { Point { x } => x }
        ";
    let analysis = analyze(source).unwrap();
    for expected in [": i32", ": Option<i32>", " -> i32"] {
        assert!(
            analysis
                .inlay_hints
                .iter()
                .any(|hint| hint.label == expected),
            "missing hint {expected:?}: {:?}",
            analysis.inlay_hints
        );
    }
    let answer = analysis
        .symbols
        .iter()
        .find(|symbol| symbol.is_definition && symbol.name == "answer")
        .unwrap();
    assert_eq!(
        answer.inferred_type,
        Some(Type::function(Vec::new(), Type::I32))
    );
    let copied = analysis
        .symbols
        .iter()
        .find(|symbol| symbol.is_definition && symbol.name == "copied")
        .unwrap();
    assert_eq!(copied.inferred_type, Some(Type::I32));
    let getter = analysis
        .symbols
        .iter()
        .find(|symbol| symbol.is_definition && symbol.name == "getter")
        .unwrap();
    assert_eq!(
        getter.inferred_type,
        Some(Type::function(Vec::new(), Type::I32))
    );
    let nested = analysis
        .symbols
        .iter()
        .find(|symbol| symbol.is_definition && symbol.name == "nested")
        .unwrap();
    assert_eq!(nested.inferred_type, Some(Type::I32));
    assert!(
        analysis.inlay_hints.iter().any(|hint| {
            &source[hint.span.start..hint.span.end] == "x" && hint.label == ": i32"
        })
    );
}

#[test]
fn infers_for_binding_types_from_builtin_and_custom_iterators() {
    let source = r#"
        struct Numbers { marker: i32 }
        struct Source { marker: i32 }
        impl Iterator for Numbers {
            type Item = i32;
            fn next(&mut self) -> Option<i32> { None }
        }
        impl IntoIterator for Source {
            type Item = i32;
            type IntoIter = Numbers;
            fn into_iter(self) -> Numbers { Numbers { marker: self.marker } }
        }
        let projected: <Source as IntoIterator>::Item = 1;
        let values = Vec::from([1, 2]);
        for array_item in [1, 2] { array_item; }
        for vec_item in values { vec_item; }
        for custom_item in Source { marker: 0 } { custom_item; }
    "#;
    let analysis = analyze(source).unwrap();
    for binding in ["array_item", "vec_item", "custom_item"] {
        assert!(
            analysis.inlay_hints.iter().any(|hint| {
                &source[hint.span.start..hint.span.end] == binding && hint.label == ": i32"
            }),
            "missing {binding}: {:?}",
            analysis.inlay_hints
        );
    }
}

#[test]
fn iterator_defaults_use_item_associated_type_not_first_generic_parameter() {
    let source = r#"
        struct Source<Key, Value> { key: Key, value: Value }
        impl<Key, Value> Iterator for Source<Key, Value> {
            type Item = Value;
            fn next(&mut self) -> Option<Value> { None }
        }
        let last = Source { key: "id", value: 7 }.last();
        let collected = Source { key: "id", value: 7 }.collect_vec();
    "#;
    let analysis = analyze(source).unwrap();
    for (binding, expected) in [("last", ": Option<i32>"), ("collected", ": Vec<i32>")] {
        assert!(
            analysis.inlay_hints.iter().any(|hint| {
                &source[hint.span.start..hint.span.end] == binding && hint.label == expected
            }),
            "missing {binding} {expected}: {:?}",
            analysis.inlay_hints
        );
    }
}

#[test]
fn infers_for_binding_types_from_self_fields() {
    let source = r#"
        struct Task { value: i32 }
        struct Board { tasks: Vec<Task> }
        impl Board {
            fn visit(self) {
                for task in self.tasks { task.value; }
            }
        }
    "#;
    let analysis = analyze(source).unwrap();
    assert!(
        analysis.inlay_hints.iter().any(|hint| {
            &source[hint.span.start..hint.span.end] == "task" && hint.label == ": Task"
        }),
        "{:?}",
        analysis.inlay_hints
    );
}

#[test]
fn resolves_macro_definitions_and_invocations() {
    let source = "macro twice($value) { $value + $value } twice!(21)";
    let analysis = analyze(source).unwrap();
    let definition = analysis
        .symbols
        .iter()
        .find(|symbol| symbol.is_definition && symbol.kind == SymbolKind::Macro)
        .unwrap();
    let reference = analysis
        .symbols
        .iter()
        .find(|symbol| !symbol.is_definition && symbol.kind == SymbolKind::Macro)
        .unwrap();
    assert_eq!(reference.definition_span, Some(definition.span));
}

#[test]
fn analyzes_modules_imports_and_builtin_namespaces() {
    let source = r#"
            mod math { pub fn answer() -> i32 { 42 } }
            use math::answer;
            let value = answer();
            std::io::println(value);
        "#;
    let analysis = analyze(source).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    assert!(analysis.symbols.iter().any(|symbol| {
        symbol.is_definition && symbol.name == "math" && symbol.kind == SymbolKind::Module
    }));
    assert!(
        analysis
            .symbols
            .iter()
            .any(|symbol| { symbol.is_definition && symbol.name == "answer" })
    );
}

#[test]
fn preserves_external_import_symbol_kinds() {
    let event_id = SymbolId {
        source: SourceId::new(2),
        local: 1,
    };
    let timing_id = SymbolId {
        source: SourceId::new(2),
        local: 2,
    };
    let exports = HashMap::from([(
        "event".into(),
        vec![
            ExternalModuleExport {
                canonical_path: "event::Event".into(),
                visibility: crate::exports::ExportVisibility::Public,
                declaration_visibility: crate::exports::ExportVisibility::Public,
                target_module: None,
                name: "Event".into(),
                span: Some(Span::in_source(SourceId::new(2), 9, 14)),
                external_function: None,
                definition_id: Some(event_id),
                kind: SymbolKind::Type,
                inferred_type: None,
                detail: Some("struct Event".into()),
                module_path: "event".into(),
                fields: Vec::new(),
                is_prelude: false,
            },
            ExternalModuleExport {
                canonical_path: "event::timing".into(),
                visibility: crate::exports::ExportVisibility::Public,
                declaration_visibility: crate::exports::ExportVisibility::Public,
                target_module: None,
                name: "timing".into(),
                span: Some(Span::in_source(SourceId::new(2), 23, 29)),
                external_function: None,
                definition_id: Some(timing_id),
                kind: SymbolKind::Function,
                inferred_type: Some(Type::function(vec![Type::I32], Type::named("Event"))),
                detail: Some("fn timing(delay: i32) -> Event".into()),
                module_path: "event".into(),
                fields: Vec::new(),
                is_prelude: false,
            },
        ],
    )]);
    let analysis = analyze_with_source_id_and_external_exports(
        "use crate::event::{Event, timing}; let event = timing(1);",
        SourceId::new(1),
        &HashMap::new(),
        &exports,
    )
    .unwrap();
    let imported_kind = |name: &str| {
        analysis
            .symbols
            .iter()
            .find(|symbol| symbol.is_definition && symbol.name == name)
            .map(|symbol| symbol.kind)
    };
    assert!(analysis.symbols.iter().any(|symbol| {
        !symbol.is_definition && symbol.name == "Event" && symbol.definition_id == Some(event_id)
    }));
    assert!(analysis.symbols.iter().any(|symbol| {
        !symbol.is_definition && symbol.name == "timing" && symbol.definition_id == Some(timing_id)
    }));
    assert_eq!(imported_kind("Event"), Some(SymbolKind::Type));
    assert_eq!(imported_kind("timing"), Some(SymbolKind::Function));
    let timing = analysis
        .symbols
        .iter()
        .find(|symbol| symbol.is_definition && symbol.name == "timing")
        .unwrap();
    assert_eq!(
        timing.inferred_type,
        Some(Type::function(vec![Type::I32], Type::named("event::Event")))
    );
    let timing_use = analysis
        .symbols
        .iter()
        .find(|symbol| !symbol.is_definition && symbol.name == "timing" && symbol.span.start < 35)
        .unwrap();
    assert_eq!(timing_use.inferred_type, timing.inferred_type);
    assert_eq!(timing_use.detail, timing.detail);
    assert!(
        analysis
            .inlay_hints
            .iter()
            .any(|hint| hint.label == ": Event")
    );
}

#[test]
fn records_hover_containers_for_types_fields_and_variants() {
    let analysis = analyze(
        r#"
        mod domain {
            pub struct Task { title: string }
            pub enum Priority { Low, High }
        }
    "#,
    )
    .unwrap();

    let container = |name: &str, kind| {
        analysis
            .symbols
            .iter()
            .find(|symbol| symbol.is_definition && symbol.name == name && symbol.kind == kind)
            .and_then(|symbol| symbol.container.clone())
    };
    assert_eq!(
        container("Task", SymbolKind::Type),
        Some(SymbolContainer::Module("domain".into()))
    );
    assert_eq!(
        container("title", SymbolKind::Field),
        Some(SymbolContainer::Type("Task".into()))
    );
    assert_eq!(
        container("High", SymbolKind::Variant),
        Some(SymbolContainer::Type("Priority".into()))
    );
}

#[test]
fn truncates_large_struct_and_enum_hover_declarations() {
    let fields = (0..10)
        .map(|index| format!("field_{index}: i32"))
        .collect::<Vec<_>>()
        .join(", ");
    let variants = (0..11)
        .map(|index| format!("Variant{index}"))
        .collect::<Vec<_>>()
        .join(", ");
    let source = format!("struct Large {{ {fields} }} enum Many {{ {variants} }}");
    let analysis = analyze(&source).unwrap();
    let detail = |name: &str| {
        analysis
            .symbols
            .iter()
            .find(|symbol| symbol.is_definition && symbol.name == name)
            .and_then(|symbol| symbol.detail.as_deref())
            .unwrap()
    };

    assert!(detail("Large").contains("// ... 2 more fields"));
    assert!(!detail("Large").contains("field_9"));
    assert!(detail("Many").contains("// ... 3 more variants"));
    assert!(!detail("Many").contains("Variant10"));
}

#[test]
fn reports_non_exhaustive_builtin_and_enum_matches() {
    let source = r#"
            enum State { Ready, Waiting(i32), Failed { code: i32 } }
            let state = State::Ready;
            match state { State::Ready => 1, State::Waiting(_) => 2 };
            match Some(1) { Some(value) => value };
            match true { true => 1 };
        "#;
    let analysis = analyze(source).unwrap();
    let messages = analysis
        .diagnostics
        .iter()
        .map(|diagnostic| diagnostic.message.as_str())
        .collect::<Vec<_>>();
    assert!(messages.iter().any(|message| message.contains("Failed")));
    assert!(messages.iter().any(|message| message.contains("None")));
    assert!(messages.iter().any(|message| message.contains("false")));
}

#[test]
fn accepts_exhaustive_matches_and_reports_unreachable_arms() {
    let source = r#"
            match Some(1) {
                Some(value) => value,
                None => 0,
                _ => -1,
                Some(_) => -2,
            };
        "#;
    let analysis = analyze(source).unwrap();
    let unreachable = analysis
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.message == "unreachable match arm")
        .count();
    assert_eq!(unreachable, 2, "{:?}", analysis.diagnostics);
    assert!(
        !analysis
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message.contains("non-exhaustive"))
    );
}

#[test]
fn reports_missing_return_paths_and_unreachable_statements() {
    let source = r#"
            fn incomplete(flag: bool) -> i32 {
                if flag { return 1; }
            }
            fn complete(flag: bool) -> i32 {
                if flag { return 1; } else { return 2; }
                3
            }
            loop {
                break;
                4;
            }
        "#;
    let analysis = analyze(source).unwrap();
    assert_eq!(
        analysis
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.message.contains("not all paths return"))
            .count(),
        1,
        "{:?}",
        analysis.diagnostics
    );
    assert_eq!(
        analysis
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.message == "unreachable statement")
            .count(),
        2,
        "{:?}",
        analysis.diagnostics
    );
}

#[test]
fn accepts_diverging_loops_and_finds_duplicate_literals() {
    let source = r#"
            fn forever() -> i32 { loop {} }
            match 1 { 1 => 1, 1 => 2, _ => 3 };
        "#;
    let analysis = analyze(source).unwrap();
    assert!(
        !analysis
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message.contains("not all paths return")),
        "{:?}",
        analysis.diagnostics
    );
    assert_eq!(
        analysis
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.message == "unreachable match arm")
            .count(),
        1,
        "{:?}",
        analysis.diagnostics
    );
}

#[test]
fn reports_moves_and_merges_definite_branch_moves() {
    let source = r#"
            fn moved(flag: bool) {
                let first = "first".to_string();
                let owner = first;
                first;

                let second = "second".to_string();
                if flag { let left = second; } else { let right = second; }
                second;

                let third = "third".to_string();
                if flag { let maybe = third; }
                third;
            }
        "#;
    let analysis = analyze(source).unwrap();
    let moved = analysis
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.message.contains("use of moved value"))
        .collect::<Vec<_>>();
    assert_eq!(moved.len(), 2, "{:?}", analysis.diagnostics);
    assert!(
        moved
            .iter()
            .any(|diagnostic| diagnostic.message.contains("first"))
    );
    assert!(
        moved
            .iter()
            .any(|diagnostic| diagnostic.message.contains("second"))
    );
}

#[test]
fn preserves_copy_values_and_allows_multiple_mutable_references() {
    let conflicting = r#"
            fn invalid() -> i32 {
                let value = 21;
                let copied = value;
                let mut target = value + copied;
                {
                    let first = &mut target;
                    let second = &mut target;
                    *first = *second;
                }
                target
            }
        "#;
    let analysis = analyze(conflicting).unwrap();
    assert!(
        analysis
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message.contains("more than once at a time")),
        "{:?}",
        analysis.diagnostics
    );

    let sequential = r#"
            fn valid() -> i32 {
                let value = 21;
                let copied = value;
                let mut target = value + copied;
                {
                    let first = &mut target;
                    *first = 10;
                    let second = &mut target;
                    *second = *second + 32;
                }
                target
            }
        "#;
    let analysis = analyze(sequential).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
}

#[test]
fn reports_mutability_borrow_and_reference_escape_errors() {
    let source = r#"
            fn valid_return(value: &i32) -> &i32 { value }
            fn invalid_return() -> &i32 {
                let local = 1;
                &local
            }
            fn invalid_local() {
                let immutable = 1;
                immutable = 2;
                let writable = &mut immutable;

                let text = "hello".to_string();
                {
                    let reference = &text;
                    let moved = text;
                    let _ = reference.len();
                }

                let value = 1;
                let wrapped = Some(&value);
            }
        "#;
    let analysis = analyze(source).unwrap();
    for expected in [
        "cannot be returned",
        "cannot assign to immutable",
        "cannot mutably reference immutable",
        "while it is referenced",
    ] {
        assert!(
            analysis
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains(expected)),
            "missing {expected:?}: {:?}",
            analysis.diagnostics
        );
    }
}

#[test]
fn propagates_reference_regions_and_borrows_through_branches() {
    let source = r#"
        fn valid(value: &i32, flag: bool) -> Option<&i32> {
            if flag { Some(value) } else { Some(value) }
        }
        fn invalid() {
            let value = "value".to_string();
            let reference = if true { Some(&value) } else { None };
            let moved = value;
            let _ = reference.is_some();
        }
    "#;
    let analysis = analyze(source).unwrap();
    assert!(
        analysis
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message.contains("while it is referenced")),
        "expected branch result to retain its borrow: {:?}",
        analysis.diagnostics
    );
}

#[test]
fn tracks_nested_generic_reference_regions_at_return_boundaries() {
    let source = r#"
        fn valid(value: &i32) -> Result<Option<&i32>, string> {
            Ok(Some(value))
        }

        fn invalid() -> Result<Option<&i32>, string> {
            let local = 1;
            Ok(Some(&local))
        }
    "#;
    let analysis = analyze(source).unwrap();
    let returns = analysis
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.message.contains("cannot be returned"))
        .collect::<Vec<_>>();
    assert_eq!(returns.len(), 1, "{:?}", analysis.diagnostics);
}

#[test]
fn releases_local_and_temporary_borrows() {
    let source = r#"
            fn inspect(value: &string) -> i32 { 1 }
            fn valid() {
                let first = "first".to_string();
                inspect(&first);
                let moved_first = first;

                let second = "second".to_string();
                { let reference = &second; }
                let moved_second = second;
            }
        "#;
    let analysis = analyze(source).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
}

#[test]
fn tracks_partial_field_moves_and_field_reinitialization() {
    let source = r#"
            struct Message { text: string, code: i32 }
            fn invalid() {
                let message = Message { text: "hello", code: 1 };
                let text = message.text;
                message.text;
                message;
            }
            fn valid() {
                let mut message = Message { text: "hello", code: 1 };
                let text = message.text;
                message.text = "again";
                let restored = message;
            }
        "#;
    let analysis = analyze(source).unwrap();
    assert_eq!(
        analysis
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.message.contains("moved place"))
            .count(),
        1,
        "{:?}",
        analysis.diagnostics
    );
    assert_eq!(
        analysis
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.message.contains("partially moved"))
            .count(),
        1,
        "{:?}",
        analysis.diagnostics
    );
}

#[test]
fn reports_basic_static_type_mismatches() {
    let source = r#"
            fn takes_int(value: i32) -> i32 { value }
            fn wrong_return() -> i32 { "wrong" }
            fn explicit_wrong() -> i32 { return "wrong"; }

            let annotated: string = 42;
            let mut assigned: i32 = 1;
            assigned = "wrong";
            takes_int("wrong");
            if 1 { 1 } else { 2 };
            let mixed = if true { 1 } else { "wrong" };
            let array = [1, "wrong"];
            let range = 0..false;
            Some(1).unwrap_or("wrong");
        "#;
    let analysis = analyze(source).unwrap();
    for expected in [
        "function result expects `i32`",
        "return value expects `i32`",
        "initializer expects `string`",
        "assigned value expects `i32`",
        "argument expects `i32`",
        "if condition expects `bool`",
        "if branch expects `i32`",
        "array element expects `i32`",
        "range bounds do not match a declared native instance",
    ] {
        assert!(
            analysis
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains(expected)),
            "missing {expected:?}: {:?}",
            analysis.diagnostics
        );
    }
}

#[test]
fn accepts_aliases_generics_and_concrete_numeric_operators() {
    let source = r#"
            type Count = i32;
            fn identity<T>(value: T) -> T { value }
            fn convert(value: f64) -> f64 { value }
            let count: Count = 42;
            let text = identity("text");
            let number = convert(1.5);
            let sum = 1 + 2;
            if true { count } else { 0 };
        "#;
    let analysis = analyze(source).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
}

#[test]
fn tracks_owned_and_borrowed_method_receivers() {
    let source = r#"
            struct Message { text: string }
            impl Message {
                fn read(&self) -> i32 { 1 }
                fn replace(&mut self, text: string) { *self = Message { text: text } }
                fn consume(self) -> i32 { 1 }
            }

            fn invalid_move() {
                let message = Message { text: "hello".to_string() };
                message.read();
                message.consume();
                message;
            }

            fn invalid_mutability() {
                let message = Message { text: "hello".to_string() };
                message.replace("next".to_string());
            }

            fn invalid_argument() {
                let mut message = Message { text: "hello".to_string() };
                message.replace(42);
            }

            fn valid() {
                let mut message = Message { text: "hello".to_string() };
                message.read();
                message.replace("next".to_string());
                message.read();
            }
        "#;
    let analysis = analyze(source).unwrap();
    for expected in [
        "use of moved value `message`",
        "cannot mutably reference immutable variable `message`",
        "argument expects `string`",
    ] {
        assert!(
            analysis
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains(expected)),
            "missing {expected:?}: {:?}",
            analysis.diagnostics
        );
    }
    assert_eq!(analysis.diagnostics.len(), 3, "{:?}", analysis.diagnostics);
}

#[test]
fn infers_generic_record_literals_in_return_positions() {
    let source = r#"
            struct Pair<T, U> { first: T, second: U }
            impl<T, U> Pair<T, U> {
                fn swap(self) -> Pair<U, T> {
                    Pair { first: self.second, second: self.first }
                }
            }
            let pair: Pair<string, i32> = Pair { first: "temperature".to_string(), second: 40 };
            let swapped = pair.swap();
        "#;
    let analysis = analyze(source).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    assert!(analysis.inlay_hints.iter().any(|hint| {
        hint.label == ": Pair<i32, string>" && &source[hint.span.start..hint.span.end] == "swapped"
    }));
    let swap_use = analysis
        .symbols
        .iter()
        .find(|symbol| !symbol.is_definition && symbol.name == "swap")
        .expect("method call symbol");
    assert_eq!(swap_use.kind, SymbolKind::Method);
    assert_eq!(
        swap_use.detail.as_deref(),
        Some("fn swap(self) -> Pair<U, T>")
    );
}

#[test]
fn recognizes_enum_variants_in_paths_and_match_patterns() {
    let source = r#"
        enum Reading<T> { Value(T), Missing, Failure { code: i32 } }
        let reading = Reading::Value(42);
        let failed = Reading::Failure { code: 503 };
        match reading {
            Reading::Value(value) => value,
            Reading::Missing => 0,
        }
        match failed { Reading::Failure { code } => code }
    "#;
    let analysis = analyze(source).unwrap();
    let reading_definition = analysis
        .symbols
        .iter()
        .find(|symbol| symbol.is_definition && symbol.name == "Reading")
        .expect("enum definition");
    let pattern_type_start = source
        .find("Reading::Value(value)")
        .expect("tuple variant pattern");
    let pattern_type = analysis
        .symbols
        .iter()
        .find(|symbol| {
            !symbol.is_definition
                && symbol.name == "Reading"
                && symbol.span.start == pattern_type_start
        })
        .expect("enum type in variant pattern");
    assert_eq!(pattern_type.kind, SymbolKind::Type);
    assert_eq!(pattern_type.definition_id, reading_definition.symbol_id);
    assert_eq!(pattern_type.detail, reading_definition.detail);
    let value_definition = analysis
        .symbols
        .iter()
        .find(|symbol| symbol.is_definition && symbol.name == "Value")
        .expect("variant definition");
    let value_uses = analysis
        .symbols
        .iter()
        .filter(|symbol| !symbol.is_definition && symbol.name == "Value")
        .collect::<Vec<_>>();
    assert!(value_uses.len() >= 2, "{value_uses:?}");
    assert!(
        value_uses.iter().all(|symbol| {
            symbol.kind == SymbolKind::Variant
                && symbol.detail.as_deref() == Some("Reading::Value(T)")
                && symbol.definition_span.is_some()
                && symbol.definition_id == value_definition.symbol_id
        }),
        "{value_uses:?}"
    );
    let missing = analysis
        .symbols
        .iter()
        .find(|symbol| !symbol.is_definition && symbol.name == "Missing")
        .expect("unit variant use");
    assert_eq!(missing.kind, SymbolKind::Variant);
    assert_eq!(missing.detail.as_deref(), Some("Reading::Missing"));
    assert!(missing.definition_span.is_some());
    let failure_uses = analysis
        .symbols
        .iter()
        .filter(|symbol| !symbol.is_definition && symbol.name == "Failure")
        .collect::<Vec<_>>();
    assert!(failure_uses.len() >= 2, "{failure_uses:?}");
    assert!(failure_uses.iter().all(|symbol| {
        symbol.kind == SymbolKind::Variant
            && symbol.detail.as_deref() == Some("Reading::Failure { code: i32 }")
            && symbol.definition_span.is_some()
    }));
}

#[test]
fn accepts_exhaustive_nested_option_matches() {
    let analysis = analyze(
        r#"
            fn describe(value: Option<Option<i32>>) -> i32 {
                match value {
                    Some(Some(number)) => number,
                    Some(None) => 0,
                    None => -1,
                }
            }
        "#,
    )
    .unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
}

#[test]
fn merges_moves_from_all_loop_break_paths() {
    let source = r#"
            fn definite() {
                let text = "owned".to_string();
                loop {
                    let consumed = text;
                    break;
                }
                text;
            }

            fn conditional(flag: bool) {
                let text = "owned".to_string();
                loop {
                    if flag {
                        let consumed = text;
                        break;
                    } else {
                        break;
                    }
                }
                text;
            }
        "#;
    let analysis = analyze(source).unwrap();
    let moved = analysis
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.message.contains("use of moved value `text`"))
        .count();
    assert_eq!(moved, 1, "{:?}", analysis.diagnostics);
}

#[test]
fn reports_integer_casts_that_can_lose_information() {
    let accepted = analyze("let index = 1_i32; index as usize").unwrap();
    assert!(
        accepted.diagnostics.is_empty(),
        "{:?}",
        accepted.diagnostics
    );

    let rejected = analyze("let value = 1usize; value as i32").unwrap();
    assert!(rejected.diagnostics.iter().any(|diagnostic| {
        diagnostic
            .message
            .contains("cannot losslessly cast `usize` to `i32`")
    }));
}

#[test]
fn types_integer_intrinsics_and_rejects_them_on_other_values() {
    let accepted = analyze(
        "let value: i32 = 1; let checked = value.checked_add(2i32); i16::try_from(1usize);",
    )
    .unwrap();
    assert!(
        accepted.diagnostics.is_empty(),
        "{:?}",
        accepted.diagnostics
    );

    let rejected = analyze(r#""text".checked_add("other")"#).unwrap();
    assert!(rejected.diagnostics.iter().any(|diagnostic| {
        diagnostic
            .message
            .contains("integer intrinsic `checked_add` is not available on `&str`")
    }));
}
