use std::rc::Rc;

use rils_execution::{
    Type, Value,
    runtime_builtins::{NativeOwnedContext, call_native_owned_symbol},
    value::{
        EnumType, NativeType, StructType, native_instance,
        record_codec::NativeRecordCodec,
        record_layout::{NativeLayoutProvider, RecordLayoutResolver},
        storage::TypedStorageContext,
    },
};
use rils_frontend::ast::{EnumVariant, GenericParameter, NamedField};
use rils_value::{DynamicLayout, DynamicValue};

fn named(name: &str, arguments: Vec<Type>) -> Type {
    Type::Named {
        name: name.into(),
        arguments,
    }
}

fn parameter() -> GenericParameter {
    GenericParameter {
        is_const: false,
        name: "T".into(),
        bounds: vec![],
        default: None,
        span: Default::default(),
    }
}

fn field(name: &str, ty: Type) -> NamedField {
    NamedField {
        name: name.into(),
        type_annotation: ty,
        span: Default::default(),
    }
}

fn structure(name: &str, fields: Vec<NamedField>) -> Rc<StructType> {
    Rc::new(StructType {
        name: name.into(),
        opaque_native: false,
        generic_parameters: vec![parameter()],
        fields,
        field_indices: Default::default(),
        methods: Default::default(),
        trait_methods: Default::default(),
        copy_policy: Default::default(),
        trait_instances: Default::default(),
        implemented_traits: Default::default(),
        associated_types: Default::default(),
    })
}

fn enumeration(record: bool) -> Rc<EnumType> {
    let payload = named("Payload", vec![Type::Variable("T".into())]);
    let variant = if record {
        EnumVariant::Record {
            name: "Value".into(),
            fields: vec![field("value", payload)],
            span: Default::default(),
        }
    } else {
        EnumVariant::Tuple {
            name: "Value".into(),
            fields: vec![payload],
            span: Default::default(),
        }
    };
    Rc::new(EnumType {
        name: "Choice".into(),
        host_definition: None,
        generic_parameters: vec![parameter()],
        variants: vec![variant],
        methods: Default::default(),
        trait_methods: Default::default(),
        copy_policy: Default::default(),
        trait_instances: Default::default(),
        implemented_traits: Default::default(),
        associated_types: Default::default(),
    })
}

struct Payload(usize);

fn descriptor(argument: Type) -> Rc<NativeType> {
    Rc::new(
        NativeType::new::<Payload>(named("Payload", vec![argument])).register_method(
            "number",
            |context| {
                context.receiver::<Payload, _>(|payload| {
                    Value::from(rils_execution::value::native_usize(payload.0))
                })
            },
        ),
    )
}

struct Provider<'a>(&'a [Rc<NativeType>]);
impl NativeLayoutProvider for Provider<'_> {
    fn snapshot(&self) -> rils_execution::value::record_layout::NativeLayoutSnapshot {
        let mut snapshot = rils_execution::value::record_layout::NativeLayoutSnapshot::default();
        for descriptor in self.0 {
            snapshot.register(descriptor.layout_handle());
        }
        snapshot
    }
}

fn transfer(
    ty: Type,
    structs: &[Rc<StructType>],
    enums: &[Rc<EnumType>],
    descriptors: &[Rc<NativeType>],
) -> Rc<NativeRecordCodec> {
    let provider = Provider(descriptors);
    let layout = RecordLayoutResolver::with_provider(structs, enums, Some(&provider))
        .resolve(&ty)
        .unwrap();
    let mut codec = NativeRecordCodec::with_definitions(structs, enums);
    for descriptor in descriptors {
        codec.register_native_type(descriptor.clone()).unwrap();
    }
    // Inactive children still need their complete declaration context.
    let value = native_instance::from_native(
        DynamicValue::none(DynamicLayout::option(layout).unwrap()).unwrap(),
        Rc::new(codec),
    )
    .unwrap();
    let symbol = rils_builtins::builtin_member("Box", "new")
        .unwrap()
        .native_symbol
        .unwrap();
    let boxed = call_native_owned_symbol(symbol, vec![value], &NativeOwnedContext::default())
        .unwrap()
        .unwrap();
    let boxed_type = Type::of_value(&boxed).unwrap();
    let tuple = TypedStorageContext::new(&[], &[])
        .construct_tuple(&Type::Tuple(vec![boxed_type]), vec![boxed])
        .unwrap();
    let Value::Dynamic(tuple) = tuple else {
        panic!("native tuple");
    };
    tuple.descriptor().metadata::<NativeRecordCodec>().unwrap()
}

fn assert_registration(codec: &NativeRecordCodec, descriptor: &Rc<NativeType>) {
    let value = codec
        .from_native(DynamicValue::from_rust(descriptor.layout_handle(), Payload(31)).unwrap())
        .unwrap();
    let Value::Native(object) = value else {
        panic!("lost native descriptor for {}", descriptor.rils_type());
    };
    assert!(Rc::ptr_eq(&object.descriptor_handle(), descriptor));
    assert_eq!(
        object
            .call("number", &[])
            .unwrap()
            .unwrap()
            .get_cloned::<usize>(),
        Ok(31)
    );
}

#[test]
fn opaque_moves_retain_instantiated_generic_struct_and_enum_fields() {
    let payload = descriptor(Type::I32);
    let container = structure(
        "Container",
        vec![field(
            "value",
            named("Payload", vec![Type::Variable("T".into())]),
        )],
    );
    let codec = transfer(
        named("Container", vec![Type::I32]),
        &[container],
        &[],
        std::slice::from_ref(&payload),
    );
    assert_registration(&codec, &payload);
    for record in [false, true] {
        let codec = transfer(
            named("Choice", vec![Type::I32]),
            &[],
            &[enumeration(record)],
            std::slice::from_ref(&payload),
        );
        assert_registration(&codec, &payload);
    }
}

#[test]
fn separate_instances_of_one_generic_declaration_keep_both_native_registrations() {
    let descriptors = [descriptor(Type::I32), descriptor(Type::String)];
    let container = structure(
        "Container",
        vec![field(
            "value",
            named("Payload", vec![Type::Variable("T".into())]),
        )],
    );
    let codec = transfer(
        Type::Tuple(vec![
            named("Container", vec![Type::I32]),
            named("Container", vec![Type::String]),
        ]),
        &[container],
        &[],
        &descriptors,
    );
    for descriptor in &descriptors {
        assert_registration(&codec, descriptor);
    }
}

#[test]
fn recursive_opaque_fields_do_not_eagerly_expand_generic_instances() {
    let payload = descriptor(Type::I32);
    for next_argument in [
        Type::Variable("T".into()),
        Type::Tuple(vec![Type::Variable("T".into())]),
    ] {
        let recursive = structure(
            "Node",
            vec![
                field("value", named("Payload", vec![Type::Variable("T".into())])),
                field(
                    "next",
                    Type::Option(Box::new(named(
                        "Box",
                        vec![named("Node", vec![next_argument])],
                    ))),
                ),
            ],
        );
        let codec = transfer(
            named("Node", vec![Type::I32]),
            &[recursive],
            &[],
            std::slice::from_ref(&payload),
        );
        assert_registration(&codec, &payload);
    }
}

#[test]
fn generic_fields_retain_only_their_concrete_native_registrations() {
    let descriptors = [descriptor(Type::I32), descriptor(Type::String)];
    let container = structure(
        "Container",
        vec![field(
            "value",
            named("Payload", vec![Type::Variable("T".into())]),
        )],
    );
    let codec = transfer(
        named("Container", vec![Type::I32]),
        &[container],
        &[],
        &descriptors,
    );
    assert_registration(&codec, &descriptors[0]);
    let unused = codec
        .from_native(DynamicValue::from_rust(descriptors[1].layout_handle(), Payload(0)).unwrap())
        .unwrap();
    assert!(
        matches!(unused, Value::Dynamic(_)),
        "unrelated native registration was retained"
    );
}

#[test]
fn recursive_sequence_transfer_retains_actual_deeper_instances_only() {
    let descriptors = [
        descriptor(Type::I32),
        descriptor(Type::Tuple(vec![Type::I32])),
        descriptor(Type::String),
    ];
    let definition = structure(
        "Node",
        vec![
            field("value", named("Payload", vec![Type::Variable("T".into())])),
            field(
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
    );
    let definitions = [definition];
    let ty = named("Node", vec![Type::I32]);
    let layout =
        RecordLayoutResolver::with_provider(&definitions, &[], Some(&Provider(&descriptors)))
            .resolve(&ty)
            .unwrap();
    let sequence = layout.record_fields().unwrap()[1].layout_handle();
    let child = sequence.sequence_item().unwrap();
    let empty =
        DynamicValue::sequence(child.record_fields().unwrap()[1].layout_handle(), vec![]).unwrap();
    let child = DynamicValue::record(
        child,
        vec![
            DynamicValue::from_rust(descriptors[1].layout_handle(), Payload(42)).unwrap(),
            empty,
        ],
    )
    .unwrap();
    let items = DynamicValue::sequence(sequence, vec![child]).unwrap();
    let root = DynamicValue::record(
        layout,
        vec![
            DynamicValue::from_rust(descriptors[0].layout_handle(), Payload(1)).unwrap(),
            items,
        ],
    )
    .unwrap();
    let mut source = NativeRecordCodec::with_definitions(&definitions, &[]);
    for descriptor in &descriptors {
        source.register_native_type(descriptor.clone()).unwrap();
    }
    let root = native_instance::from_native(root, Rc::new(source)).unwrap();
    let tuple = TypedStorageContext::new(&[], &[])
        .construct_tuple(&Type::Tuple(vec![ty]), vec![root])
        .unwrap();
    let Value::Dynamic(tuple) = tuple else {
        panic!("native tuple")
    };
    let codec = tuple.descriptor().metadata::<NativeRecordCodec>().unwrap();
    assert_registration(&codec, &descriptors[0]);
    assert_registration(&codec, &descriptors[1]);
    let unused = codec
        .from_native(DynamicValue::from_rust(descriptors[2].layout_handle(), Payload(0)).unwrap())
        .unwrap();
    assert!(matches!(unused, Value::Dynamic(_)));
}
