use super::StandardBridge;
use crate::{
    Type, Value,
    value::{EnumType, StructType, record_codec::NativeRecordCodec},
};
use rils_frontend::{
    ast::{EnumVariant, NamedField, Stmt},
    semantic::DeclarationTypeResolver,
};
use rils_stdlib::native::bridge::{NativeBridge, NativeOutput, OutputContext};
use rils_stdlib::stdlib::iterator::Iter;
use rils_value::DynamicValue;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

#[path = "../fixtures/recursive_native_outputs.rs"]
mod fixture;
use fixture::*;

fn bridge() -> StandardBridge {
    let mut bridge = StandardBridge::new();
    let source = include_str!("../fixtures/recursive_native_outputs.rils");
    let program = rils_frontend::parse(rils_frontend::lex(source).unwrap()).unwrap();
    let resolver = DeclarationTypeResolver::from_programs([(&[][..], &program)]);
    let fields = |fields: Vec<NamedField>| {
        fields
            .into_iter()
            .map(|mut field| {
                field.type_annotation = resolver.resolve(&field.type_annotation, &[]);
                field
            })
            .collect()
    };
    for statement in program.statements {
        match statement {
            Stmt::Struct {
                name,
                generic_parameters,
                fields: declared,
                ..
            } => {
                bridge.declarations.structs.push(Rc::new(StructType {
                    name,
                    generic_parameters,
                    fields: fields(declared.into_iter().map(|field| field.field).collect()),
                    opaque_native: false,
                    field_indices: Default::default(),
                    methods: Default::default(),
                    trait_methods: Default::default(),
                    copy_policy: Default::default(),
                    implemented_traits: Default::default(),
                    trait_instances: Default::default(),
                    associated_types: Default::default(),
                }));
            }
            Stmt::Enum {
                name,
                generic_parameters,
                variants,
                ..
            } => {
                let variants = variants
                    .into_iter()
                    .map(|variant| match variant {
                        EnumVariant::Tuple { name, fields, span } => EnumVariant::Tuple {
                            name,
                            span,
                            fields: fields.iter().map(|ty| resolver.resolve(ty, &[])).collect(),
                        },
                        EnumVariant::Record {
                            name,
                            fields: declared,
                            span,
                        } => EnumVariant::Record {
                            name,
                            span,
                            fields: fields(declared),
                        },
                        unit => unit,
                    })
                    .collect();
                bridge.declarations.enums.push(Rc::new(EnumType {
                    name,
                    generic_parameters,
                    variants,
                    host_definition: None,
                    methods: Default::default(),
                    trait_methods: Default::default(),
                    copy_policy: Default::default(),
                    implemented_traits: Default::default(),
                    trait_instances: Default::default(),
                    associated_types: Default::default(),
                }));
            }
            _ => panic!("fixture only declares types"),
        }
    }
    bridge.codec = Rc::new(RefCell::new(NativeRecordCodec::with_definitions(
        &bridge.declarations.structs,
        &bridge.declarations.enums,
    )));
    bridge
}

fn node(depth: usize) -> Node<i32> {
    Node {
        value: depth as i32,
        children: if depth == 0 {
            vec![]
        } else {
            vec![node(depth - 1)]
        },
    }
}

#[test]
fn owned_inputs_decode_recursive_records_sums_and_nested_standard_containers() {
    let bridge = bridge();
    for depth in [0, 1, 8, 32] {
        let value = bridge.output(node(depth)).unwrap();
        let mut decoded: Node<i32> = bridge.input(value).unwrap();
        for expected in (0..=depth).rev() {
            assert_eq!(decoded.value, expected as i32);
            if expected > 0 {
                decoded = decoded.children.pop().unwrap();
            }
        }
    }
    let value = bridge
        .output(Left {
            children: vec![Right {
                children: vec![Left { children: vec![] }],
            }],
        })
        .unwrap();
    let decoded: Left = bridge.input(value).unwrap();
    assert_eq!(decoded.children[0].children.len(), 1);
    let value = bridge
        .output(Tree::Branch {
            children: vec![Tree::Empty, Tree::Leaf(42)],
        })
        .unwrap();
    let Tree::Branch { children } = bridge.input::<Tree>(value).unwrap() else {
        panic!("expected branch")
    };
    assert!(matches!(children.as_slice(), [Tree::Empty, Tree::Leaf(42)]));
    use rils_stdlib::stdlib::{option::Option as NativeOption, result::Result as NativeResult};
    for present in [false, true] {
        let value = if present {
            NativeOption::Some(vec![(42_i32, "owned".to_owned())])
        } else {
            NativeOption::None
        };
        let value = bridge.output(NativeResult::<_, String>::Ok(value)).unwrap();
        let decoded: Result<Option<Vec<(i32, String)>>, String> = bridge.input(value).unwrap();
        assert_eq!(
            decoded.unwrap(),
            present.then(|| vec![(42, "owned".to_owned())])
        );
    }
    type Nested = NativeOption<Vec<(i32, String)>>;
    let error = bridge
        .output(NativeResult::<Nested, String>::Err(
            "owned error".to_owned(),
        ))
        .unwrap();
    let decoded: Result<Option<Vec<(i32, String)>>, String> = bridge.input(error).unwrap();
    assert_eq!(decoded.unwrap_err(), "owned error");
}

fn check_node(mut output: DynamicValue, depth: usize) {
    assert_eq!(
        output.take_field(0).unwrap().into_rust::<i32>().ok(),
        Some(depth as i32)
    );
    let mut children = output.take_field(1).unwrap();
    assert_eq!(children.sequence_len().unwrap(), usize::from(depth > 0));
    let mut children = children.drain_sequence().unwrap();
    if depth > 0 {
        check_node(children.next().unwrap().unwrap(), depth - 1);
    }
    assert!(children.next().is_none());
}

#[test]
fn recursive_records_enums_and_mutual_dependencies_prepare_from_every_root() {
    for depth in [0, 1, 8, 32] {
        let bridge = bridge();
        let plan = bridge.plan::<Node<i32>>().unwrap();
        let children = bridge.plan::<Vec<Node<i32>>>().unwrap();
        let weak_codec = Rc::downgrade(&bridge.codec);
        drop(bridge);
        check_node(plan.encode(node(depth)).unwrap(), depth);
        assert_eq!(
            children
                .encode(vec![node(depth)])
                .unwrap()
                .sequence_len()
                .unwrap(),
            1
        );
        drop(plan);
        drop(children);
        assert!(weak_codec.upgrade().is_none());
    }
    for reverse in [false, true] {
        let bridge = bridge();
        if reverse {
            bridge.plan::<Right>().unwrap();
        }
        let plan = bridge.plan::<Left>().unwrap();
        let value = Left {
            children: vec![Right {
                children: vec![Left { children: vec![] }],
            }],
        };
        assert_eq!(
            plan.encode(value).unwrap().descriptor().rils_type(),
            &Left::output_type()
        );
        for value in [
            Tree::Empty,
            Tree::Leaf(42),
            Tree::Branch {
                children: vec![Tree::Leaf(7), Tree::Empty],
            },
        ] {
            let output = bridge.output(value).unwrap();
            assert_eq!(Type::of_value(&output), Some(Tree::output_type()));
        }
        let output = bridge
            .output(Node {
                value: "root".to_owned(),
                children: vec![Node {
                    value: "leaf".to_owned(),
                    children: vec![],
                }],
            })
            .unwrap();
        assert_eq!(Type::of_value(&output), Some(Node::<String>::output_type()));
    }
}

fn lazy_node(depth: usize, polls: Rc<Cell<usize>>) -> LazyNode {
    let counter = polls.clone();
    LazyNode {
        branches: if depth == 0 {
            vec![]
        } else {
            vec![lazy_node(depth - 1, polls.clone())]
        },
        children: Iter::from_generator((0..usize::from(depth > 0)).map(move |_| {
            counter.set(counter.get() + 1);
            lazy_node(depth - 1, polls.clone())
        })),
        labels: Iter::from_generator(std::iter::once(42)),
    }
}

#[test]
fn recursive_generators_keep_plans_after_context_drop_without_a_reference_cycle() {
    let bridge = bridge();
    let weak_codec = Rc::downgrade(&bridge.codec);
    let polls = Rc::new(Cell::new(0));
    let mut output = bridge
        .plan::<LazyNode>()
        .unwrap()
        .encode(lazy_node(2, polls.clone()))
        .unwrap();
    assert_eq!(polls.get(), 0);
    assert_eq!(output.take_field(0).unwrap().sequence_len().unwrap(), 1);
    let iterator = bridge
        .codec
        .borrow()
        .from_native(output.take_field(1).unwrap())
        .unwrap();
    drop(output);
    drop(bridge);
    let Value::Native(iterator) = iterator else {
        panic!("generator")
    };
    let child = iterator
        .call(crate::value::native_ops::NEXT, &[])
        .unwrap()
        .unwrap();
    assert_eq!(polls.get(), 1);
    assert_eq!(
        Type::of_value(&child),
        Some(Type::Option(Box::new(LazyNode::output_type())))
    );
    drop(child);
    drop(iterator);
    assert!(
        weak_codec.upgrade().is_none(),
        "plan group must not retain itself"
    );
}

#[test]
fn failed_recursive_element_conversion_drops_partial_and_remaining_inputs_once() {
    use rils_stdlib::native::bridge::OutputPlan;
    struct Tracked {
        drops: Rc<Cell<usize>>,
        fail: bool,
    }
    impl Drop for Tracked {
        fn drop(&mut self) {
            self.drops.set(self.drops.get() + 1);
        }
    }
    impl NativeOutput for Tracked {
        fn output_type() -> Type {
            Type::I32
        }
        fn prepare(context: &impl OutputContext) -> Result<OutputPlan<Self>, String> {
            let raw = context.plan::<i32>()?;
            Ok(OutputPlan::new(raw.layout()?, move |value: Self, _| {
                if value.fail {
                    Err("recursive element failure".into())
                } else {
                    raw.encode(42)
                }
            }))
        }
    }
    let bridge = bridge();
    let weak_codec = Rc::downgrade(&bridge.codec);
    let drops = Rc::new(Cell::new(0));
    let tracked = |fail| Tracked {
        drops: drops.clone(),
        fail,
    };
    let input = vec![
        Node {
            value: tracked(false),
            children: vec![Node {
                value: tracked(true),
                children: vec![],
            }],
        },
        Node {
            value: tracked(false),
            children: vec![],
        },
    ];
    let Value::Native(iterator) = bridge
        .output(Iter::from_generator(input.into_iter()))
        .unwrap()
    else {
        panic!("generator")
    };
    drop(bridge);
    assert_eq!(drops.get(), 0);
    assert_eq!(
        iterator
            .call(crate::value::native_ops::NEXT, &[])
            .unwrap()
            .unwrap_err(),
        "recursive element failure"
    );
    assert_eq!(drops.get(), 2);
    drop(iterator);
    assert_eq!(drops.get(), 3);
    assert!(weak_codec.upgrade().is_none());
}
