use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
};

use rils_execution::{
    RilsValue, Type, Value,
    environment::{AccessError, StorageSlot},
    value::{
        EnumType, HostObject, HostType, ReferenceValue, StructType,
        native_instance::{NativeInstancePlace, definition},
        record_codec::NativeRecordCodec,
        storage::TypedStorageContext,
    },
};
use rils_frontend::{
    ast::{EnumVariant, NamedField, Stmt},
    lex, parse,
    semantic::DeclarationTypeResolver,
};
use rils_value::DynamicPathStep;

mod pattern_probes;

#[derive(Default)]
struct Declarations {
    structs: Vec<Rc<StructType>>,
    enums: Vec<Rc<EnumType>>,
}

impl Declarations {
    fn fixture() -> Self {
        let program =
            parse(lex(include_str!("fixtures/native_instances/declarations.rils")).unwrap())
                .unwrap();
        let resolver = DeclarationTypeResolver::from_programs([(&[][..], &program)]);
        let resolve_fields = |fields: Vec<NamedField>| {
            fields
                .into_iter()
                .map(|mut field| {
                    field.type_annotation = resolver.resolve(&field.type_annotation, &[]);
                    field
                })
                .collect()
        };
        let mut declarations = Self::default();
        for statement in program.statements {
            match statement {
                Stmt::Struct {
                    name,
                    generic_parameters,
                    fields,
                    ..
                } => declarations.structs.push(Rc::new(StructType {
                    name,
                    generic_parameters,
                    fields: resolve_fields(fields.into_iter().map(|field| field.field).collect()),
                    field_indices: Default::default(),
                    opaque_native: false,
                    methods: RefCell::default(),
                    trait_methods: RefCell::default(),
                    copy_policy: Default::default(),
                    trait_instances: Default::default(),
                    implemented_traits: RefCell::default(),
                    associated_types: RefCell::default(),
                })),
                Stmt::Enum {
                    name,
                    generic_parameters,
                    variants,
                    ..
                } => declarations.enums.push(Rc::new(EnumType {
                    host_definition: None,
                    name,
                    generic_parameters,
                    variants: variants
                        .into_iter()
                        .map(|variant| match variant {
                            EnumVariant::Tuple { name, fields, span } => EnumVariant::Tuple {
                                name,
                                span,
                                fields: fields.iter().map(|ty| resolver.resolve(ty, &[])).collect(),
                            },
                            EnumVariant::Record { name, fields, span } => EnumVariant::Record {
                                name,
                                span,
                                fields: resolve_fields(fields),
                            },
                            unit => unit,
                        })
                        .collect(),
                    methods: RefCell::default(),
                    trait_methods: RefCell::default(),
                    copy_policy: Default::default(),
                    trait_instances: Default::default(),
                    implemented_traits: RefCell::default(),
                    associated_types: RefCell::default(),
                })),
                Stmt::Impl {
                    target: Type::Named { name, .. },
                    trait_name: Some(trait_name),
                    ..
                } => {
                    if let Some(definition) = declarations
                        .structs
                        .iter()
                        .find(|definition| definition.name == name)
                    {
                        definition
                            .implemented_traits
                            .borrow_mut()
                            .insert(trait_name);
                    } else if let Some(definition) = declarations
                        .enums
                        .iter()
                        .find(|definition| definition.name == name)
                    {
                        definition
                            .implemented_traits
                            .borrow_mut()
                            .insert(trait_name);
                    }
                }
                _ => panic!("unexpected fixture declaration"),
            }
        }
        declarations
    }

    fn context(&self) -> TypedStorageContext<'_> {
        TypedStorageContext::new(&self.structs, &self.enums)
    }

    fn record(&self, name: &str, arguments: Vec<Type>, fields: Vec<(&str, Value)>) -> Value {
        self.try_record(name, arguments, fields).unwrap()
    }

    fn try_record(
        &self,
        name: &str,
        arguments: Vec<Type>,
        fields: Vec<(&str, Value)>,
    ) -> Result<Value, String> {
        self.context().construct_record(
            &Type::Named {
                name: name.into(),
                arguments,
            },
            None,
            fields
                .into_iter()
                .map(|(name, value)| (name.into(), value))
                .collect(),
        )
    }

    fn owned(&self, text: &str) -> Value {
        self.record(
            "Owned",
            vec![],
            vec![
                (
                    "text",
                    Value::from(rils_execution::value::native_string(text)),
                ),
                ("number", Value::from(rils_execution::value::native_i32(42))),
            ],
        )
    }

    fn choice(&self, variant: &str, fields: ChoiceFields, item: Type) -> Value {
        self.try_choice(variant, fields, item).unwrap()
    }

    fn try_choice(&self, variant: &str, fields: ChoiceFields, item: Type) -> Result<Value, String> {
        let ty = Type::Named {
            name: self.enums[0].name.clone(),
            arguments: vec![item],
        };
        match fields {
            ChoiceFields::Unit => self.context().construct_unit_variant(&ty, variant),
            ChoiceFields::Tuple(fields) => {
                self.context().construct_tuple_variant(&ty, variant, fields)
            }
            ChoiceFields::Record(fields) => {
                self.context().construct_record(&ty, Some(variant), fields)
            }
        }
    }
}

enum ChoiceFields {
    Unit,
    Tuple(Vec<Value>),
    Record(HashMap<String, Value>),
}

#[test]
fn nested_native_sums_preserve_nominal_declarations_during_owned_extraction() {
    use rils_execution::value::{
        dynamic_option, dynamic_result, native_instance::record_definition,
    };
    let declarations = Declarations::fixture();
    let option_type = Type::Option(Box::new(Type::named("Owned")));
    let result_type = Type::Result(Box::new(option_type.clone()), Box::new(Type::String));
    let inner = declarations
        .context()
        .construct_option(&option_type, Some(declarations.owned("nested")))
        .unwrap();
    let outer = declarations
        .context()
        .construct_result(&result_type, Ok(inner))
        .unwrap();
    let inner = dynamic_result::take_owned(outer).unwrap().unwrap();
    assert!(matches!(inner, Value::Dynamic(_)));
    assert_eq!(Type::of_value(&inner), Some(option_type));
    let record = dynamic_option::take_owned(inner).unwrap().unwrap();
    let retained = record_definition(&record).unwrap().unwrap();
    assert!(Rc::ptr_eq(&retained, &declarations.structs[1]));
    assert!(!record.is_copy(), "fields alone do not imply Copy");
    assert_eq!(
        place(&record)
            .field("text")
            .unwrap()
            .take()
            .unwrap()
            .get_cloned::<String>()
            .ok()
            .as_deref(),
        Some("nested")
    );
}

#[test]
fn native_sum_probes_and_bindings_use_original_non_clone_payloads() {
    use rils_execution::value::{borrowed_sum::Branch, native_instance::record_definition, sum};
    let declarations = Declarations::fixture();
    for branch in [Branch::Some, Branch::Ok, Branch::Err] {
        let item = declarations.owned("original");
        let value = match branch {
            Branch::Some => declarations
                .context()
                .construct_option(&Type::Option(Box::new(Type::named("Owned"))), Some(item)),
            Branch::Ok => declarations.context().construct_result(
                &Type::Result(Box::new(Type::named("Owned")), Box::new(Type::String)),
                Ok(item),
            ),
            Branch::Err => declarations.context().construct_result(
                &Type::Result(Box::new(Type::I32), Box::new(Type::named("Owned"))),
                Err(item),
            ),
            _ => unreachable!(),
        }
        .unwrap();
        assert_eq!(sum::branch(&value).unwrap(), Some(branch));
        let (symbol, expected) = match branch {
            Branch::Some => ("core::option::option::is_some", true),
            Branch::Ok => ("core::result::result::is_ok", true),
            Branch::Err => ("core::result::result::is_ok", false),
            _ => unreachable!(),
        };
        assert_eq!(
            rils_execution::runtime_builtins::call_native_symbol(
                symbol,
                std::slice::from_ref(&value)
            ),
            Some(Ok(Value::from(rils_execution::value::native_bool(
                expected
            ))))
        );
        let probe = sum::borrow_payload(&value, branch).unwrap();
        assert!(Rc::ptr_eq(
            &record_definition(&probe).unwrap().unwrap(),
            &declarations.structs[1]
        ));
        assert!(
            sum::bind_payload(&value, branch).is_err(),
            "a probe must block the move"
        );
        drop(probe);
        let item = sum::bind_payload(&value, branch).unwrap();
        assert!(Rc::ptr_eq(
            &record_definition(&item).unwrap().unwrap(),
            &declarations.structs[1]
        ));
        assert_eq!(
            place(&item)
                .field("text")
                .unwrap()
                .take()
                .unwrap()
                .get_cloned::<String>()
                .ok()
                .as_deref(),
            Some("original")
        );
        assert!(sum::branch(&value).is_err());
        assert_eq!(value.to_string(), "<moved>");
        assert_eq!(format!("{value:#?}"), "<moved>");
    }
}

#[test]
fn native_sum_extraction_rejects_conflicting_nominal_contexts() {
    use rils_execution::value::dynamic_option;
    let source = Declarations::fixture();
    let other = Declarations::fixture();
    let value = source
        .context()
        .construct_option(
            &Type::Option(Box::new(Type::named("Owned"))),
            Some(source.owned("source")),
        )
        .unwrap();
    let error = dynamic_option::take_owned_with_definitions(value, &other.structs, &other.enums)
        .unwrap_err();
    assert!(error.contains("conflicting native declaration"), "{error}");
}

#[test]
fn only_error_propagation_may_change_an_inactive_result_type() {
    use rils_execution::value::dynamic_result;
    let declarations = Declarations::fixture();
    let source = Type::Result(Box::new(Type::I32), Box::new(Type::named("Owned")));
    let target = Type::Result(Box::new(Type::String), Box::new(Type::named("Owned")));
    let context = declarations.context();
    let value = context
        .construct_result(&source, Err(declarations.owned("source")))
        .unwrap();
    assert!(context.apply_declared(value, &target).is_err());
    let value = context
        .construct_result(&source, Err(declarations.owned("propagated")))
        .unwrap();
    let value = context.propagate_result_error(value, &target).unwrap();
    assert_eq!(Type::of_value(&value), Some(target));
    let item = dynamic_result::take_owned(value).unwrap().unwrap_err();
    assert_eq!(
        place(&item)
            .field("text")
            .unwrap()
            .take()
            .unwrap()
            .get_cloned::<String>()
            .ok()
            .as_deref(),
        Some("propagated")
    );
}

fn place(value: &Value) -> NativeInstancePlace {
    let Value::Dynamic(object) = value else {
        panic!("native instance")
    };
    NativeInstancePlace::new(object.clone()).unwrap()
}

#[test]
fn owner_moves_refills_and_preserves_nested_native_instances() {
    let declarations = Declarations::fixture();
    let value = declarations.record(
        "Outer",
        vec![],
        vec![("inner", declarations.owned("original"))],
    );
    let root = place(&value);
    let inner = root.field("inner").unwrap();
    let text = inner.field("text").unwrap();
    assert_eq!(
        text.take().unwrap().get_cloned::<String>().ok().as_deref(),
        Some("original")
    );
    assert!(text.take().is_err());
    assert!(value.is_partially_moved());
    assert!(value.clone_owned().is_err());
    assert!(root.borrow(false, None).is_err());
    assert!(inner.take().is_err());
    assert_eq!(
        inner
            .field("number")
            .unwrap()
            .take()
            .unwrap()
            .get_cloned::<i32>()
            .ok(),
        Some(42)
    );
    assert!(
        text.assign(Value::from(rils_execution::value::native_i32(1)))
            .is_err()
    );
    assert!(value.is_partially_moved());
    text.assign(Value::from(rils_execution::value::native_string(
        "refilled",
    )))
    .unwrap();
    assert!(!value.is_partially_moved());
    let moved = inner.take().unwrap();
    assert!(
        matches!(moved, Value::Dynamic(_)),
        "moving a user field must retain native storage"
    );
    assert_eq!(Type::of_value(&moved), Some(Type::named("Owned")));
    assert!(value.is_partially_moved());
    inner.assign(moved).unwrap();
    assert!(!value.is_partially_moved());
    assert_eq!(
        inner
            .field("text")
            .unwrap()
            .take()
            .unwrap()
            .get_cloned::<String>()
            .ok()
            .as_deref(),
        Some("refilled")
    );
}

#[test]
fn storage_take_rejects_partial_moves_and_reassignment_keeps_the_descriptor() {
    let declarations = Declarations::fixture();
    let value = declarations.owned("first");
    let mut storage = StorageSlot::uninitialized(true);
    storage.initialize(value);
    let root = place(&storage.read().unwrap());
    root.field("text").unwrap().take().unwrap();
    assert!(matches!(storage.take(), Err(AccessError::PartiallyMoved)));
    root.field("text")
        .unwrap()
        .assign(Value::from(rils_execution::value::native_string(
            "restored",
        )))
        .unwrap();
    drop(root);
    drop(storage.take().unwrap());
    storage.assign(declarations.owned("second")).unwrap();
    let value = storage.read().unwrap();
    let Value::Dynamic(object) = &value else {
        panic!("reassignment lost native declaration")
    };
    let Some(rils_execution::value::Declaration::StructType(actual)) = definition(object) else {
        panic!("struct identity")
    };
    assert!(Rc::ptr_eq(&actual, &declarations.structs[1]));
    assert_eq!(
        place(&value)
            .field("text")
            .unwrap()
            .take()
            .unwrap()
            .get_cloned::<String>()
            .ok()
            .as_deref(),
        Some("second")
    );
}

#[test]
fn copy_owners_are_independent_and_mutable_references_share_one_place() {
    let declarations = Declarations::fixture();
    let value = declarations.record(
        "Point",
        vec![],
        vec![
            ("x", Value::from(rils_execution::value::native_i32(1))),
            ("y", Value::from(rils_execution::value::native_i32(2))),
        ],
    );
    assert!(value.is_copy());
    let copied = value.clone_owned().unwrap();
    let root = place(&value);
    let first = root.field("x").unwrap().borrow(true, None).unwrap();
    let second = root.field("x").unwrap().borrow(true, None).unwrap();
    first
        .write(Value::from(rils_execution::value::native_i32(41)))
        .unwrap();
    assert_eq!(
        second
            .copy_native()
            .unwrap()
            .unwrap()
            .get_cloned::<i32>()
            .ok(),
        Some(41)
    );
    second
        .write(Value::from(rils_execution::value::native_i32(42)))
        .unwrap();
    assert_eq!(
        root.field("x")
            .unwrap()
            .take()
            .unwrap()
            .get_cloned::<i32>()
            .ok(),
        Some(42)
    );
    assert_eq!(
        place(&copied)
            .field("x")
            .unwrap()
            .take()
            .unwrap()
            .get_cloned::<i32>()
            .ok(),
        Some(1)
    );
    let Value::Dynamic(original) = &value else {
        unreachable!()
    };
    let Value::Dynamic(copied) = copied else {
        unreachable!()
    };
    assert!(!original.same_storage(&copied));
}

#[test]
fn leases_block_moves_and_parent_replacement_but_allow_other_fields() {
    let declarations = Declarations::fixture();
    let value = declarations.record("Outer", vec![], vec![("inner", declarations.owned("live"))]);
    let inner = place(&value).field("inner").unwrap();
    let text = inner.field("text").unwrap();
    let reference = Rc::new(text.borrow(false, None).unwrap());
    assert!(text.take().unwrap_err().contains("referenced"));
    assert!(
        text.assign(Value::from(rils_execution::value::native_string("blocked")))
            .is_err()
    );
    assert!(inner.assign(declarations.owned("blocked")).is_err());
    inner
        .field("number")
        .unwrap()
        .assign(Value::from(rils_execution::value::native_i32(7)))
        .unwrap();
    assert_eq!(
        RilsValue::new(Value::from_reference(reference.clone()))
            .get_cloned::<String>()
            .unwrap(),
        "live"
    );
    drop(reference);
    inner.assign(declarations.owned("replaced")).unwrap();
    assert!(!value.is_partially_moved());
}

#[test]
fn host_field_handles_keep_the_original_bytes_owner_without_snapshots() {
    let declarations = Declarations::fixture();
    let value = declarations.record(
        "Outer",
        vec![],
        vec![("inner", declarations.owned("borrowed"))],
    );
    let root = place(&value);
    let result = RilsValue::new(value);
    assert_eq!(result.struct_name().as_deref(), Some("Outer"));
    assert_eq!(result.field_name(0).as_deref(), Some("inner"));
    assert!(result.field(1).is_err());
    let inner = result.field(0).unwrap();
    assert_eq!(inner.struct_name().as_deref(), Some("Owned"));
    let text = inner.field(0).unwrap();
    assert_eq!(
        text.with_ref::<String, _>(|text| text.as_str().to_owned())
            .unwrap(),
        "borrowed"
    );
    let number = inner.field(1).unwrap();
    root.field("inner")
        .unwrap()
        .field("number")
        .unwrap()
        .borrow(true, None)
        .unwrap()
        .write(Value::from(rils_execution::value::native_i32(9)))
        .unwrap();
    assert_eq!(number.get_cloned::<i32>().unwrap(), 9);
    assert!(root.field("inner").unwrap().take().is_err());
    drop(result);
    drop(inner);
    assert_eq!(text.get_cloned::<String>().unwrap(), "borrowed");
    drop(text);
    drop(number);
    assert!(root.field("inner").unwrap().take().is_ok());
}

#[test]
fn generic_enum_variants_and_nested_sum_sequence_paths_track_partial_moves() {
    let declarations = Declarations::fixture();
    let item_type = Type::named("Owned");
    for variant in ["Empty", "Tuple", "Record"] {
        let payload = match variant {
            "Empty" => ChoiceFields::Unit,
            "Tuple" => ChoiceFields::Tuple(vec![declarations.owned("tuple")]),
            _ => ChoiceFields::Record(HashMap::from([(
                "item".into(),
                declarations.owned("record"),
            )])),
        };
        let value = declarations.choice(variant, payload, item_type.clone());
        assert_eq!(
            Type::of_value(&value),
            Some(Type::Named {
                name: "Choice".into(),
                arguments: vec![item_type.clone()]
            })
        );
        assert!(!value.is_partially_moved());
        let index = match variant {
            "Empty" => 0,
            "Tuple" => 1,
            _ => 2,
        };
        let active = place(&value)
            .project(DynamicPathStep::Variant(index))
            .unwrap();
        if index > 0 {
            let item = active.field(if index == 1 { "0" } else { "item" }).unwrap();
            let moved = item.field("text").unwrap().take().unwrap();
            assert!(value.is_partially_moved());
            item.field("text").unwrap().assign(moved).unwrap();
            assert!(!value.is_partially_moved());
        }
        assert!(
            place(&value)
                .project(DynamicPathStep::Variant((index + 1) % 3))
                .is_err()
        );
    }
    let choice_type = Type::Named {
        name: "Choice".into(),
        arguments: vec![item_type.clone()],
    };
    let wrapped = declarations.record(
        "Wrapped",
        vec![],
        vec![(
            "item",
            declarations
                .context()
                .construct_option(
                    &Type::Option(Box::new(choice_type)),
                    Some(declarations.choice(
                        "Record",
                        ChoiceFields::Record(HashMap::from([(
                            "item".into(),
                            declarations.owned("wrapped"),
                        )])),
                        item_type.clone(),
                    )),
                )
                .unwrap(),
        )],
    );
    let nested = place(&wrapped)
        .field("item")
        .unwrap()
        .project(DynamicPathStep::Some)
        .unwrap()
        .project(DynamicPathStep::Variant(2))
        .unwrap()
        .field("item")
        .unwrap()
        .field("text")
        .unwrap();
    let text = nested.take().unwrap();
    assert!(wrapped.is_partially_moved());
    nested.assign(text).unwrap();
    assert!(!wrapped.is_partially_moved());

    let listed = declarations.record(
        "Listed",
        vec![],
        vec![("items", {
            let context = rils_execution::runtime_builtins::NativeOwnedContext {
                structs: declarations.structs.clone(),
                enums: declarations.enums.clone(),
                ..Default::default()
            };
            let vec_ty = Type::Named {
                name: "Vec".into(),
                arguments: vec![item_type.clone()],
            };
            let vec_value = rils_execution::runtime_builtins::call_native_constructor_symbol(
                rils_builtins::builtin_member("Vec", "new")
                    .unwrap()
                    .native_symbol
                    .unwrap(),
                Vec::new(),
                &context,
                Some(&vec_ty),
            )
            .unwrap()
            .unwrap();
            let slot = Rc::new(RefCell::new(
                rils_execution::environment::StorageSlot::uninitialized(true),
            ));
            slot.borrow_mut().initialize(vec_value);
            let receiver =
                Value::from_reference(Rc::new(ReferenceValue::new_storage(slot.clone(), true)));
            rils_execution::runtime_builtins::call_native_owned_symbol(
                rils_builtins::builtin_member("Vec", "push")
                    .unwrap()
                    .native_symbol
                    .unwrap(),
                vec![receiver, declarations.owned("listed")],
                &context,
            )
            .unwrap()
            .unwrap();
            slot.borrow_mut().take().unwrap()
        })],
    );
    let nested = place(&listed)
        .field("items")
        .unwrap()
        .project(DynamicPathStep::Index(0))
        .unwrap()
        .field("text")
        .unwrap();
    let text = nested.take().unwrap();
    assert!(listed.is_partially_moved());
    nested.assign(text).unwrap();
    assert!(!listed.is_partially_moved());
}

#[test]
fn moved_and_replaced_host_fields_drop_exactly_once() {
    struct Probe(Rc<Cell<usize>>);
    impl Drop for Probe {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }
    let declarations = Declarations::fixture();
    let host = Rc::new(HostType {
        name: "Host".into(),
        base_types: HashSet::new(),
        copy: false,
        methods: RefCell::default(),
    });
    let first_drops = Rc::new(Cell::new(0));
    let second_drops = Rc::new(Cell::new(0));
    let replacement_drops = Rc::new(Cell::new(0));
    let host_value = |drops: &Rc<Cell<usize>>| {
        Value::HostObject(Rc::new(HostObject {
            type_definition: host.clone(),
            payload: Rc::new(Probe(drops.clone())),
        }))
    };
    let hosts = [host.clone()];
    let value = TypedStorageContext::with_hosts(&declarations.structs, &declarations.enums, &hosts)
        .construct_record(
            &Type::named("HostHolder"),
            None,
            HashMap::from([
                ("first".into(), host_value(&first_drops)),
                ("second".into(), host_value(&second_drops)),
            ]),
        )
        .unwrap();
    let root = place(&value);
    let moved = root.field("first").unwrap().take().unwrap();
    root.field("second")
        .unwrap()
        .assign(host_value(&replacement_drops))
        .unwrap();
    assert_eq!(second_drops.get(), 1);
    assert_eq!(first_drops.get(), 0);
    drop(root);
    drop(value);
    assert_eq!(replacement_drops.get(), 1);
    assert_eq!(first_drops.get(), 0);
    drop(moved);
    assert_eq!(first_drops.get(), 1);
}

#[test]
fn root_references_keep_declarations_and_local_origins() {
    let declarations = Declarations::fixture();
    let environment = rils_execution::environment::Environment::global();
    let value = declarations.owned("root");
    environment.borrow_mut().define("record", value, true, None);
    let storage = environment.borrow().slot("record").unwrap();
    let reference = Rc::new(ReferenceValue::new_storage(storage.clone(), true));
    let Some(rils_execution::value::Declaration::StructType(definition)) =
        reference.native_type_definition().unwrap()
    else {
        panic!("native definition")
    };
    assert!(Rc::ptr_eq(&definition, &declarations.structs[1]));
    let text = Rc::new(reference.project_native_field("text").unwrap().unwrap());
    assert!(text.is_local_to(&environment));
    assert!(storage.borrow_mut().take().is_err());
    text.write(Value::from(rils_execution::value::native_string("changed")))
        .unwrap();
    assert_eq!(
        RilsValue::new(Value::from_reference(text.clone()))
            .get_cloned::<String>()
            .unwrap(),
        "changed"
    );
    drop(text);
    drop(reference);
    assert!(storage.borrow_mut().take().is_ok());
}

#[test]
fn owned_conversion_rejects_shared_non_copy_payloads_instead_of_cloning() {
    let declarations = Declarations::fixture();
    let source = Value::from(rils_execution::value::native_string("shared"));
    assert!(
        declarations
            .try_record(
                "Owned",
                vec![],
                vec![
                    ("text", source.clone()),
                    ("number", Value::from(rils_execution::value::native_i32(42)))
                ],
            )
            .is_err()
    );
    assert_eq!(
        source.get_cloned::<String>().ok().as_deref(),
        Some("shared")
    );
    let value = declarations.owned("original");
    let text = place(&value).field("text").unwrap();
    assert!(text.assign(source.clone()).is_err());
    assert_eq!(
        text.take().unwrap().get_cloned::<String>().ok().as_deref(),
        Some("original")
    );

    let shared = declarations.owned("native shared");
    let outer = declarations.record(
        "Outer",
        vec![],
        vec![("inner", declarations.owned("untouched"))],
    );
    assert!(
        place(&outer)
            .field("inner")
            .unwrap()
            .assign(shared.clone())
            .is_err()
    );
    assert_eq!(
        place(&shared)
            .field("text")
            .unwrap()
            .take()
            .unwrap()
            .get_cloned::<String>()
            .ok()
            .as_deref(),
        Some("native shared")
    );
    assert_eq!(
        place(&outer)
            .field("inner")
            .unwrap()
            .field("text")
            .unwrap()
            .take()
            .unwrap()
            .get_cloned::<String>()
            .ok()
            .as_deref(),
        Some("untouched")
    );
}

#[test]
fn generic_instance_fields_keep_reference_and_callback_identities() {
    use rils_execution::{FunctionSignature, value::HostFunction};
    let declarations = Declarations::fixture();
    let callback_type = Type::function(vec![Type::I32], Type::I32);
    let callback = Rc::new(HostFunction {
        name: "increment".into(),
        min_arity: 1,
        max_arity: 1,
        signature: Some(FunctionSignature::fixed(vec![Type::I32], Type::I32)),
        function: Rc::new(|arguments| {
            Ok(Value::from(rils_execution::value::native_i32(
                arguments[0].get_cloned::<i32>().unwrap() + 1,
            )))
        }),
    });
    let value = declarations.record(
        "Holder",
        vec![callback_type.clone()],
        vec![("item", Value::from_callable(callback.clone()))],
    );
    assert_eq!(
        Type::of_value(&value),
        Some(Type::Named {
            name: "Holder".into(),
            arguments: vec![callback_type]
        })
    );
    assert!(
        !value.is_copy(),
        "the callback field is Copy, but Holder has no Copy impl"
    );
    let Some(extracted) = (place(&value).field("item").unwrap().take().unwrap())
        .as_callable::<rils_execution::value::HostFunction>()
    else {
        panic!("callback")
    };
    assert!(Rc::ptr_eq(&extracted, &callback));
    assert_eq!(
        (extracted.function)(vec![Value::from(rils_execution::value::native_i32(41))])
            .unwrap()
            .get_cloned::<i32>()
            .ok(),
        Some(42)
    );

    let environment = rils_execution::environment::Environment::global();
    environment.borrow_mut().define(
        "number",
        Value::from(rils_execution::value::native_i32(1)),
        true,
        Some(Type::I32),
    );
    let storage = environment.borrow().slot("number").unwrap();
    let reference = Rc::new(ReferenceValue::new_storage(storage.clone(), true));
    let reference_type = Type::Reference {
        mutable: true,
        inner: Box::new(Type::I32),
    };
    let value = declarations.record(
        "Holder",
        vec![reference_type],
        vec![("item", Value::from_reference(reference.clone()))],
    );
    assert!(value.contains_local_reference(&environment));
    assert!(!value.is_copy());
    assert!(value.clone_owned().is_err());
    let Some(extracted) = (place(&value).field("item").unwrap().take().unwrap()).as_reference()
    else {
        panic!("reference")
    };
    drop(value);
    assert!(Rc::ptr_eq(&extracted, &reference));
    extracted
        .write(Value::from(rils_execution::value::native_i32(42)))
        .unwrap();
    assert_eq!(
        storage.borrow().read().unwrap().get_cloned::<i32>().ok(),
        Some(42)
    );
}

#[test]
fn enum_copy_requires_an_explicit_declaration_and_copy_fields_in_every_variant() {
    for declared in [false, true] {
        for eligible in [false, true] {
            let declarations = Declarations::fixture();
            if declared {
                declarations.enums[0]
                    .implemented_traits
                    .borrow_mut()
                    .extend(["Clone".into(), "Copy".into()]);
            }
            for variant in ["Empty", "Tuple", "Record"] {
                let item_type = if eligible {
                    Type::I32
                } else {
                    Type::named("Owned")
                };
                let item = || {
                    if eligible {
                        Value::from(rils_execution::value::native_i32(42))
                    } else {
                        declarations.owned("non Copy")
                    }
                };
                let payload = match variant {
                    "Empty" => ChoiceFields::Unit,
                    "Tuple" => ChoiceFields::Tuple(vec![item()]),
                    _ => ChoiceFields::Record(HashMap::from([("item".into(), item())])),
                };
                let result = declarations.try_choice(variant, payload, item_type);
                if declared && !eligible {
                    assert!(
                        result.err().unwrap().contains("non-Copy fields"),
                        "{variant}: inactive variants must be checked"
                    );
                    continue;
                }
                let value = result.unwrap();
                assert_eq!(
                    value.is_copy(),
                    declared && eligible,
                    "{variant}: explicit Copy policy"
                );
                let mut storage = StorageSlot::uninitialized(false);
                storage.initialize(value);
                drop(storage.take().unwrap());
                assert_eq!(
                    storage.take().is_ok(),
                    declared && eligible,
                    "{variant}: ownership policy"
                );
            }
        }
    }
}

#[test]
fn native_codec_moves_retain_exact_declarations_and_explicit_copy_policy() {
    for declared in [false, true] {
        let declarations = Declarations::fixture();
        if declared {
            declarations.enums[0]
                .implemented_traits
                .borrow_mut()
                .extend(["Clone".into(), "Copy".into()]);
        }
        for variant in ["Empty", "Tuple", "Record"] {
            let fields = match variant {
                "Empty" => ChoiceFields::Unit,
                "Tuple" => {
                    ChoiceFields::Tuple(vec![Value::from(rils_execution::value::native_i32(42))])
                }
                _ => ChoiceFields::Record(HashMap::from([(
                    "item".into(),
                    Value::from(rils_execution::value::native_i32(42)),
                )])),
            };
            let value = declarations.choice(variant, fields, Type::I32);
            let ty = Type::of_value(&value).unwrap();
            let mut codec = NativeRecordCodec::new();
            let bytes = codec
                .into_native(value, declarations.context().layout(&ty).unwrap())
                .unwrap();
            let value = codec.from_native(bytes).unwrap();
            let Value::Dynamic(object) = &value else {
                panic!("native instance");
            };
            let Some(rils_execution::value::Declaration::EnumType(definition)) = definition(object)
            else {
                panic!("retained enum declaration");
            };
            assert!(Rc::ptr_eq(&definition, &declarations.enums[0]));
            assert_eq!(Type::of_value(&value), Some(ty));
            assert_eq!(value.is_copy(), declared, "{variant}: explicit Copy");
            let mut slot = StorageSlot::uninitialized(false);
            slot.initialize(value);
            drop(slot.take().unwrap());
            assert_eq!(slot.take().is_ok(), declared);
        }
    }
}

#[test]
fn native_codec_rejects_conflicting_declaration_identities() {
    let source = Declarations::fixture();
    let other = Declarations::fixture();
    let value = source.record(
        "Point",
        vec![],
        vec![
            ("x", Value::from(rils_execution::value::native_i32(1))),
            ("y", Value::from(rils_execution::value::native_i32(2))),
        ],
    );
    let mut codec = NativeRecordCodec::with_definitions(&other.structs, &other.enums);
    let error = codec
        .into_native(
            value,
            source.context().layout(&Type::named("Point")).unwrap(),
        )
        .err()
        .unwrap();
    assert!(error.contains("conflicting native declaration for `Point`"));
}

#[test]
fn enum_projections_keep_native_metadata_original_bytes_and_lexical_leases() {
    use rils_execution::value::native_instance::{
        borrow_field, borrow_variant_field, enum_variant,
    };
    let declarations = Declarations::fixture();
    for (index, variant, name) in [(1, "Tuple", "0"), (2, "Record", "item")] {
        let child = declarations.owned("original");
        let payload = if index == 1 {
            ChoiceFields::Tuple(vec![child])
        } else {
            ChoiceFields::Record(HashMap::from([("item".into(), child)]))
        };
        let value = declarations.choice(variant, payload, Type::named("Owned"));
        let active = enum_variant(&value).unwrap().unwrap();
        assert!(Rc::ptr_eq(&active.definition, &declarations.enums[0]));
        assert_eq!(active.index, index);
        let owner = place(&value)
            .project(DynamicPathStep::Variant(index))
            .unwrap()
            .field(name)
            .unwrap();
        let child = borrow_variant_field(&value, index, name).unwrap();
        let number = borrow_field(&child, "number").unwrap();
        owner
            .field("number")
            .unwrap()
            .borrow(true, None)
            .unwrap()
            .write(Value::from(rils_execution::value::native_i32(43)))
            .unwrap();
        assert_eq!(RilsValue::new(number).get_cloned::<i32>().unwrap(), 43);
        assert!(
            owner.take().is_err(),
            "child reference prevents an ancestor move"
        );
        drop(child);
        let moved = owner.take().unwrap();
        assert!(
            matches!(moved, Value::Dynamic(_)),
            "enum child must stay native"
        );
        assert!(value.is_partially_moved());
        owner.assign(moved).unwrap();
        assert!(!value.is_partially_moved());
        let slot = Rc::new(RefCell::new(StorageSlot::uninitialized(true)));
        slot.borrow_mut().initialize(value);
        let reference =
            Value::from_reference(Rc::new(ReferenceValue::new_storage(slot.clone(), true)));
        let field = borrow_variant_field(&reference, index, name).unwrap();
        drop(reference);
        assert!(
            slot.borrow_mut().take().is_err(),
            "projected field retains source lease"
        );
        drop(field);
        assert!(slot.borrow_mut().take().is_ok());
    }
}
