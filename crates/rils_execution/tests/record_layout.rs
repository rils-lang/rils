use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
};

use rils_execution::{
    Type, Value,
    value::{
        EnumType, StructType,
        native_instance::NativeInstancePlace,
        record_layout::{NativeLayoutProvider, RecordLayoutResolver},
        storage::TypedStorageContext,
    },
};
use rils_frontend::{
    Span,
    ast::{EnumVariant, GenericParameter, NamedField},
};
use rils_value::{DynamicLayout, DynamicValue};

fn definition(name: &str, generics: &[&str], fields: Vec<(&str, Type)>) -> Rc<StructType> {
    Rc::new(StructType {
        field_indices: Default::default(),
        name: name.into(),
        opaque_native: false,
        generic_parameters: generics
            .iter()
            .map(|name| GenericParameter {
                is_const: false,
                name: (*name).into(),
                bounds: vec![],
                default: None,
                span: Span::default(),
            })
            .collect(),
        fields: fields
            .into_iter()
            .map(|(name, type_annotation)| NamedField {
                name: name.into(),
                type_annotation,
                span: Span::default(),
            })
            .collect(),
        methods: RefCell::new(HashMap::new()),
        trait_methods: RefCell::new(HashMap::new()),
        copy_policy: Default::default(),
        trait_instances: Default::default(),
        implemented_traits: RefCell::new(HashSet::new()),
        associated_types: RefCell::new(HashMap::new()),
    })
}

fn named(name: &str, arguments: Vec<Type>) -> Type {
    Type::Named {
        name: name.into(),
        arguments,
    }
}

#[test]
fn nominal_layout_copy_requires_an_explicit_valid_declaration() {
    for (declared, field_type, expected) in [
        (false, Type::I32, Some(false)),
        (true, Type::I32, Some(true)),
        (false, Type::String, Some(false)),
        (true, Type::String, None),
    ] {
        let record = definition("Record", &[], vec![("field", field_type)]);
        if declared {
            record.implemented_traits.borrow_mut().insert("Copy".into());
        }
        let definitions = [record];
        let result = RecordLayoutResolver::new(&definitions).resolve(&Type::named("Record"));
        if let Some(copy) = expected {
            assert_eq!(result.unwrap().is_copy(), copy);
        } else {
            assert!(result.err().unwrap().contains("non-Copy fields"));
        }
    }
    let inner = definition("Inner", &[], vec![("field", Type::I32)]);
    let outer = definition("Outer", &[], vec![("inner", Type::named("Inner"))]);
    outer.implemented_traits.borrow_mut().insert("Copy".into());
    let definitions = [inner, outer];
    assert!(
        RecordLayoutResolver::new(&definitions)
            .resolve(&Type::named("Outer"))
            .err()
            .unwrap()
            .contains("non-Copy fields")
    );
}

struct VecLayoutProvider;

impl NativeLayoutProvider for VecLayoutProvider {
    fn snapshot(&self) -> rils_execution::value::record_layout::NativeLayoutSnapshot {
        static FACTORIES: &[rils_native::LayoutRegistration] = &[rils_native::LayoutRegistration {
            matches: |ty| matches!(ty, Type::Named { name, arguments } if name == "Bag" && arguments.len() == 1),
            layout: |ty, context| {
                let Type::Named { arguments, .. } = ty else {
                    return None;
                };
                Some(Ok(DynamicLayout::sequence_deferred::<
                    rils_stdlib::storage::Contiguous,
                >(
                    ty.clone(), context.defer(&arguments[0])
                )))
            },
        }];
        rils_execution::value::record_layout::NativeLayoutSnapshot::default()
            .with_factories(FACTORIES)
    }
}

#[test]
fn declaration_provider_resolves_nested_generic_collection_fields() {
    let definitions = vec![definition(
        "Boxed",
        &["T"],
        vec![("items", named("Bag", vec![Type::Variable("T".into())]))],
    )];
    let provider = VecLayoutProvider;
    let mut resolver = RecordLayoutResolver::with_provider(&definitions, &[], Some(&provider));
    let boxed = resolver.resolve(&named("Boxed", vec![Type::I32])).unwrap();
    let sequence = boxed.record_fields().unwrap()[0].layout();
    assert_eq!(sequence.sequence_item().unwrap().rils_type(), &Type::I32);
}

#[test]
fn resolves_generic_enum_payloads_as_tagged_native_layouts() {
    let enums = vec![Rc::new(EnumType {
        host_definition: None,
        name: "Choice".into(),
        generic_parameters: vec![GenericParameter {
            is_const: false,
            name: "T".into(),
            bounds: vec![],
            default: None,
            span: Span::default(),
        }],
        variants: vec![
            EnumVariant::Unit {
                name: "Empty".into(),
                span: Span::default(),
            },
            EnumVariant::Record {
                name: "Filled".into(),
                fields: vec![NamedField {
                    name: "item".into(),
                    type_annotation: Type::Variable("T".into()),
                    span: Span::default(),
                }],
                span: Span::default(),
            },
        ],
        methods: RefCell::new(HashMap::new()),
        trait_methods: RefCell::new(HashMap::new()),
        copy_policy: Default::default(),
        trait_instances: Default::default(),
        implemented_traits: RefCell::new(HashSet::new()),
        associated_types: RefCell::new(HashMap::new()),
    })];
    let structs = vec![definition(
        "Outer",
        &[],
        vec![("choice", named("Choice", vec![Type::I32]))],
    )];
    let mut resolver = RecordLayoutResolver::with_enums(&structs, &enums);
    let choice_type = named("Choice", vec![Type::I32]);
    let choice = resolver.resolve(&choice_type).unwrap();
    assert_eq!(choice.variant_alternatives().unwrap().len(), 2);
    let filled = choice.variant_alternatives().unwrap()[1].clone();
    let item = DynamicValue::from_rust(resolver.resolve(&Type::I32).unwrap(), 17_i32).unwrap();
    let payload = DynamicValue::record(filled, vec![item]).unwrap();
    let selected = DynamicValue::variant(choice, 1, payload).unwrap();
    let mut outer = DynamicValue::record(
        resolver.resolve(&Type::named("Outer")).unwrap(),
        vec![selected],
    )
    .unwrap();
    let (index, mut payload) = outer.take_field_path(&[0]).unwrap().take_variant().unwrap();
    assert_eq!(index, 1);
    assert_eq!(
        payload.take_field(0).unwrap().with::<i32, _>(|n| *n),
        Ok(17)
    );
}

#[test]
fn resolves_concrete_generic_struct_fields_from_runtime_declarations() {
    let declarations = vec![
        definition(
            "Holder",
            &["T"],
            vec![
                ("item", Type::Variable("T".into())),
                ("backup", Type::Option(Box::new(Type::Variable("T".into())))),
            ],
        ),
        definition(
            "Outer",
            &[],
            vec![("inner", named("Holder", vec![Type::I32]))],
        ),
    ];
    let mut resolver = RecordLayoutResolver::new(&declarations);
    let outer_type = Type::named("Outer");
    let outer = resolver.resolve(&outer_type).unwrap();
    assert!(Rc::ptr_eq(&outer, &resolver.resolve(&outer_type).unwrap()));
    let inner = resolver.resolve(&named("Holder", vec![Type::I32])).unwrap();
    assert_eq!(inner.record_field_index("item"), Some(0));
    assert_eq!(
        inner.record_fields().unwrap()[1].layout().rils_type(),
        &Type::Option(Box::new(Type::I32))
    );
    assert!(Rc::ptr_eq(
        &inner,
        &resolver.resolve(&named("Holder", vec![Type::I32])).unwrap()
    ));
    assert_eq!(
        outer.record_fields().unwrap()[0].layout().rils_type(),
        &named("Holder", vec![Type::I32])
    );

    let integer = resolver.resolve(&Type::I32).unwrap();
    let optional = resolver
        .resolve(&Type::Option(Box::new(Type::I32)))
        .unwrap();
    let inner_value = DynamicValue::record(
        inner,
        vec![
            DynamicValue::from_rust(integer, 23_i32).unwrap(),
            DynamicValue::none(optional).unwrap(),
        ],
    )
    .unwrap();
    let mut outer_value = DynamicValue::record(outer, vec![inner_value]).unwrap();
    assert_eq!(
        outer_value.with_field_path::<i32, _>(&[0, 0], |n| *n),
        Ok(23)
    );
    outer_value
        .with_field_path_mut::<i32, _>(&[0, 0], |n| *n += 1)
        .unwrap();
    let mut inner_value = outer_value.take_field(0).unwrap();
    assert_eq!(
        inner_value.take_field(0).unwrap().with::<i32, _>(|n| *n),
        Ok(24)
    );
}

#[test]
fn nests_tuples_and_arrays_in_record_bytes_without_value_slots() {
    let pair_type = Type::Tuple(vec![Type::I32, Type::String]);
    let array_type = Type::Array {
        element: Box::new(pair_type.clone()),
        length: 2,
    };
    let declarations = vec![definition(
        "Group",
        &[],
        vec![("items", array_type.clone())],
    )];
    let mut resolver = RecordLayoutResolver::new(&declarations);
    let integer = resolver.resolve(&Type::I32).unwrap();
    let string = resolver.resolve(&Type::String).unwrap();
    let tuple = resolver.resolve(&pair_type).unwrap();
    let array = resolver.resolve(&array_type).unwrap();
    let pair = |number, label: &str| {
        DynamicValue::record(
            tuple.clone(),
            vec![
                DynamicValue::from_rust(integer.clone(), number).unwrap(),
                DynamicValue::from_rust(
                    string.clone(),
                    rils_stdlib::stdlib::string::String::from(label.to_owned()),
                )
                .unwrap(),
            ],
        )
        .unwrap()
    };
    let items = DynamicValue::record(array, vec![pair(1, "one"), pair(2, "two")]).unwrap();
    let mut group = DynamicValue::record(
        resolver.resolve(&Type::named("Group")).unwrap(),
        vec![items],
    )
    .unwrap();
    assert_eq!(group.with_field_path::<i32, _>(&[0, 1, 0], |n| *n), Ok(2));
    group
        .with_field_path_mut::<i32, _>(&[0, 1, 0], |n| *n = 3)
        .unwrap();
    assert_eq!(group.with_field_path::<i32, _>(&[0, 1, 0], |n| *n), Ok(3));
    let moved = group.take_field_path(&[0, 1, 0]).unwrap();
    assert_eq!(moved.with::<i32, _>(|n| *n), Ok(3));
    assert!(group.with_field_path::<i32, _>(&[0, 1, 0], |n| *n).is_err());
    assert_eq!(group.with_field_path::<i32, _>(&[0, 0, 0], |n| *n), Ok(1));
    group.put_field_path(&[0, 1, 0], moved).unwrap();
    assert_eq!(group.with_field_path::<i32, _>(&[0, 1, 0], |n| *n), Ok(3));
    assert!(group.with_field_path::<u64, _>(&[0, 1, 0], |n| *n).is_err());
    assert!(group.with_field_path::<i32, _>(&[0, 2, 0], |n| *n).is_err());
}

#[test]
fn rejects_recursive_or_unregistered_field_layouts() {
    let declarations = vec![
        definition("Loop", &[], vec![("again", Type::named("Loop"))]),
        definition(
            "Unsupported",
            &[],
            vec![("items", Type::Slice(Box::new(Type::I32)))],
        ),
        definition(
            "Generic",
            &["T"],
            vec![("item", Type::Variable("T".into()))],
        ),
    ];
    let mut resolver = RecordLayoutResolver::new(&declarations);
    assert!(
        resolver
            .resolve(&Type::named("Loop"))
            .err()
            .unwrap()
            .contains("infinite inline size")
    );
    assert!(
        resolver
            .resolve(&Type::named("Unsupported"))
            .err()
            .unwrap()
            .contains("no native layout")
    );
    assert!(
        resolver
            .resolve(&Type::named("Generic"))
            .err()
            .unwrap()
            .contains("requires 1 type arguments")
    );
    assert!(
        resolver
            .resolve(&Type::named("Missing"))
            .err()
            .unwrap()
            .contains("no user struct or enum declaration")
    );
}

#[test]
fn direct_layout_requests_reject_expanding_generic_declarations() {
    let growing = named(
        "Growing",
        vec![Type::Tuple(vec![Type::Variable("T".into())])],
    );
    for field in [
        growing.clone(),
        Type::Option(Box::new(growing.clone())),
        named("Option", vec![growing.clone()]),
        named("Wrap", vec![growing]),
    ] {
        let definitions = [
            definition("Growing", &["T"], vec![("next", field)]),
            definition("Wrap", &["T"], vec![("value", Type::Variable("T".into()))]),
        ];
        let mut resolver = RecordLayoutResolver::new(&definitions);
        // An unused invalid declaration does not prevent unrelated host requests.
        assert!(resolver.resolve(&Type::I32).is_ok());
        for _ in 0..2 {
            let error = resolver
                .resolve(&named("Growing", vec![Type::I32]))
                .err()
                .expect("recursive declaration");
            assert!(
                error.contains("Growing.next") && error.contains("infinite inline size"),
                "{error}"
            );
        }
        assert!(
            resolver
                .resolve(&named("Wrap", vec![named("Wrap", vec![Type::I32])]))
                .is_ok()
        );
    }
}

#[test]
fn direct_layout_declarations_keep_nominal_identity_and_reject_duplicates() {
    for container in ["Box", "app::Box"] {
        let declarations = [
            definition(
                container,
                &["T"],
                vec![("value", Type::Variable("T".into()))],
            ),
            definition(
                "Node",
                &[],
                vec![("next", named(container, vec![Type::named("Node")]))],
            ),
        ];
        let error = RecordLayoutResolver::new(&declarations)
            .resolve(&Type::named("Node"))
            .err()
            .unwrap();
        assert!(error.contains("infinite inline size"), "{error}");
        assert!(
            RecordLayoutResolver::new(&declarations)
                .resolve(&named(container, vec![named(container, vec![Type::I32])]))
                .is_ok()
        );
        for duplicate in [
            declarations[0].clone(),
            definition(container, &["T"], vec![]),
        ] {
            let definitions = [declarations[0].clone(), duplicate];
            let error = RecordLayoutResolver::new(&definitions)
                .resolve(&named(container, vec![Type::I32]))
                .err()
                .unwrap();
            assert!(error.contains("duplicate layout declaration"), "{error}");
        }
    }
}

#[test]
fn native_record_fields_follow_declaration_order_and_reject_missing_fields() {
    let definition = definition(
        "Pair",
        &[],
        vec![("first", Type::I32), ("second", Type::I32)],
    );
    let fields = HashMap::from([
        (
            "second".into(),
            Value::from(rils_execution::value::native_i32(2)),
        ),
        (
            "first".into(),
            Value::from(rils_execution::value::native_i32(1)),
        ),
    ]);
    let declarations = [definition.clone()];
    let context = TypedStorageContext::new(&declarations, &[]);
    let Value::Dynamic(value) = context
        .construct_record(&Type::named("Pair"), None, fields)
        .unwrap()
    else {
        panic!("native record");
    };
    let layout = value.descriptor().layout();
    assert_eq!(definition.field_index("first"), Some(0));
    assert_eq!(definition.field_index("second"), Some(1));
    assert_eq!(layout.record_field_index("first"), Some(0));
    assert_eq!(layout.record_field_index("second"), Some(1));
    let place = NativeInstancePlace::new(value).unwrap();
    assert_eq!(
        place
            .field("first")
            .unwrap()
            .take()
            .unwrap()
            .get_cloned::<i32>()
            .ok(),
        Some(1)
    );
    assert_eq!(
        place
            .field("second")
            .unwrap()
            .take()
            .unwrap()
            .get_cloned::<i32>()
            .ok(),
        Some(2)
    );
    assert!(place.field("missing").is_err());
    assert!(
        context
            .construct_record(&Type::named("Pair"), None, HashMap::new())
            .is_err()
    );
}

#[test]
fn recursive_layout_contracts_compare_fields_without_unfolding_growing_families() {
    let build = |leaf_type| {
        let definitions = [
            definition(
                "Node",
                &["T"],
                vec![
                    ("data", Type::named("Leaf")),
                    (
                        "children",
                        named(
                            "Vec",
                            vec![named(
                                "Node",
                                vec![Type::Tuple(vec![Type::Variable("T".into())])],
                            )],
                        ),
                    ),
                ],
            ),
            definition("Leaf", &[], vec![("value", leaf_type)]),
        ];
        RecordLayoutResolver::new(&definitions)
            .resolve(&named("Vec", vec![named("Node", vec![Type::I32])]))
            .unwrap()
    };
    let first = build(Type::I32);
    let compatible = build(Type::I32);
    let conflict = build(Type::Char);
    let nodes = first.domain().node_count();
    assert!(first.compatible_with(&compatible));
    assert!(!first.compatible_with(&conflict));
    assert_eq!(first.domain().node_count(), nodes);
    assert!(first.sequence_item().is_ok());
}

#[test]
fn delayed_layout_sources_freeze_copy_policy_and_do_not_keep_runtime_declarations() {
    let declaration = definition("Leaf", &[], vec![("value", Type::I32)]);
    let weak = Rc::downgrade(&declaration);
    let layout = RecordLayoutResolver::new(std::slice::from_ref(&declaration))
        .resolve(&named("Vec", vec![Type::named("Leaf")]))
        .unwrap();
    declaration
        .implemented_traits
        .borrow_mut()
        .insert("Copy".into());
    assert!(!layout.sequence_item().unwrap().is_copy());
    drop(declaration);
    assert!(weak.upgrade().is_none());
    assert!(!layout.sequence_item().unwrap().is_copy());
}

#[test]
fn delayed_contracts_check_registered_rust_leaves_at_every_concrete_instance() {
    struct Leaves(Vec<Rc<DynamicLayout>>);
    impl NativeLayoutProvider for Leaves {
        fn snapshot(&self) -> rils_execution::value::record_layout::NativeLayoutSnapshot {
            let mut result = rils_execution::value::record_layout::NativeLayoutSnapshot::default();
            for layout in &self.0 {
                result.register(layout.clone());
            }
            result
        }
    }
    let build = |alternate| {
        let leaf = named("Leaf", vec![Type::Tuple(vec![Type::I32])]);
        let leaves = Leaves(vec![if alternate {
            DynamicLayout::of::<u32>(leaf)
        } else {
            DynamicLayout::of::<i32>(leaf)
        }]);
        let definitions = [definition(
            "Node",
            &["T"],
            vec![
                ("data", named("Leaf", vec![Type::Variable("T".into())])),
                (
                    "children",
                    named(
                        "Vec",
                        vec![named(
                            "Node",
                            vec![Type::Tuple(vec![Type::Variable("T".into())])],
                        )],
                    ),
                ),
            ],
        )];
        RecordLayoutResolver::with_provider(&definitions, &[], Some(&leaves))
            .resolve(&named("Vec", vec![named("Node", vec![Type::I32])]))
            .unwrap()
    };
    assert!(build(false).compatible_with(&build(false)));
    assert!(!build(false).compatible_with(&build(true)));
}

#[test]
fn delayed_contracts_preserve_generic_bounds_defaults_and_const_identity() {
    let build = |change| {
        let mut declaration = definition("Item", &["T"], vec![]);
        let parameter = &mut Rc::get_mut(&mut declaration).unwrap().generic_parameters[0];
        match change {
            1 => parameter.bounds.push(Type::named("Copy")),
            2 => parameter.default = Some(Type::I32),
            3 => parameter.is_const = true,
            _ => {}
        }
        RecordLayoutResolver::new(&[declaration])
            .resolve(&named("Vec", vec![named("Item", vec![Type::I32])]))
            .unwrap()
    };
    let base = build(0);
    assert!(base.compatible_with(&build(0)));
    for change in 1..=3 {
        assert!(!base.compatible_with(&build(change)));
    }
}
