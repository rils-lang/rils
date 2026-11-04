use std::{cell::Cell, fmt, rc::Rc};

use rils_native::FormatChild;
use rils_stdlib::native;
use rils_syntax::{
    Type,
    format::{FormatAlignment, FormatKind, FormatSpec},
};
use rils_value::{DynamicLayout, DynamicValue, DynamicValueRef};

fn integer(value: i32) -> DynamicValue {
    DynamicValue::from_rust(DynamicLayout::copy_of::<i32>(Type::I32), value).unwrap()
}

fn aggregate(ty: Type, fields: Vec<(&str, DynamicValue)>) -> DynamicValue {
    let layout = DynamicLayout::aggregate(
        ty,
        fields
            .iter()
            .map(|(name, value)| ((*name).into(), value.layout_handle()))
            .collect(),
    )
    .unwrap();
    DynamicValue::record(layout, fields.into_iter().map(|(_, value)| value).collect()).unwrap()
}

fn tuple(values: Vec<DynamicValue>) -> DynamicValue {
    let ty = Type::Tuple(
        values
            .iter()
            .map(|value| value.descriptor().rils_type().clone())
            .collect(),
    );
    let fields = values
        .iter()
        .enumerate()
        .map(|(index, value)| (index.to_string(), value.layout_handle()))
        .collect();
    DynamicValue::record(DynamicLayout::aggregate(ty, fields).unwrap(), values).unwrap()
}

fn array(values: Vec<DynamicValue>) -> DynamicValue {
    DynamicValue::record(
        DynamicLayout::array(DynamicLayout::copy_of::<i32>(Type::I32), values.len()).unwrap(),
        values,
    )
    .unwrap()
}

fn variant(name: &str, payload: DynamicValue) -> DynamicValue {
    DynamicValue::variant(
        DynamicLayout::named_variant(
            Type::named("Choice"),
            vec![(name.into(), payload.layout_handle())],
        )
        .unwrap(),
        0,
        payload,
    )
    .unwrap()
}

fn visit(
    view: DynamicValueRef<'_>,
    formatter: &mut fmt::Formatter<'_>,
    spec: &FormatSpec,
) -> fmt::Result {
    native::registry()
        .format_view(&view, formatter, spec, &visit)
        .expect("test value must have a declaration-owned format")
        .map_err(|_| fmt::Error)?
}

fn render(
    value: &DynamicValue,
    spec: &FormatSpec,
    child: FormatChild<'_>,
) -> Result<String, String> {
    native::registry()
        .render_view(&value.view(), spec, child)
        .expect("structural format registration must be collected")
}

#[test]
fn registered_structure_formats_real_record_tuple_array_and_variant_layouts() {
    for (value, expected) in [
        (
            DynamicValue::from_rust(DynamicLayout::copy_of::<()>(Type::Unit), ()).unwrap(),
            "()",
        ),
        (tuple(vec![]), "()"),
        (tuple(vec![integer(7)]), "(7,)"),
        (tuple(vec![integer(7), integer(8)]), "(7, 8)"),
        (array(vec![]), "[]"),
        (array(vec![integer(7), integer(8)]), "[7, 8]"),
        (aggregate(Type::named("Empty"), vec![]), "Empty {  }"),
        (
            aggregate(
                Type::named("Point"),
                vec![("x", integer(7)), ("y", integer(8))],
            ),
            "Point { x: 7, y: 8 }",
        ),
        (
            variant(
                "Unit",
                DynamicValue::from_rust(DynamicLayout::copy_of::<()>(Type::Unit), ()).unwrap(),
            ),
            "Choice::Unit",
        ),
        (variant("Empty", tuple(vec![])), "Choice::Empty()"),
        (variant("One", tuple(vec![integer(7)])), "Choice::One(7)"),
        (
            variant("Nested", tuple(vec![tuple(vec![integer(7)])])),
            "Choice::Nested((7,))",
        ),
        (
            variant(
                "Record",
                aggregate(Type::named("Choice::Record"), vec![("x", integer(7))]),
            ),
            "Choice::Record { x: 7 }",
        ),
    ] {
        for kind in [FormatKind::Display, FormatKind::Debug] {
            for alternate in [false, true] {
                assert_eq!(
                    render(
                        &value,
                        &FormatSpec {
                            kind,
                            alternate,
                            ..FormatSpec::default()
                        },
                        &visit
                    )
                    .unwrap(),
                    expected,
                    "{}, {kind:?}, alternate={alternate}",
                    value.descriptor().rils_type(),
                );
            }
        }
    }
}

#[test]
fn nested_sum_and_sequence_policies_keep_their_registered_spelling() {
    let item = tuple(vec![integer(7)]);
    let some =
        DynamicValue::some(DynamicLayout::option(item.layout_handle()).unwrap(), item).unwrap();
    let result_layout = DynamicLayout::variant(
        Type::Result(
            Box::new(some.descriptor().rils_type().clone()),
            Box::new(Type::Unit),
        ),
        vec![
            some.layout_handle(),
            DynamicLayout::copy_of::<()>(Type::Unit),
        ],
    )
    .unwrap();
    let result = DynamicValue::variant(result_layout, 0, some).unwrap();
    let vector = DynamicValue::sequence(
        DynamicLayout::sequence::<rils_stdlib::storage::Contiguous>(
            Type::Named {
                name: "Vec".into(),
                arguments: vec![result.descriptor().rils_type().clone()],
            },
            result.layout_handle(),
        ),
        vec![result],
    )
    .unwrap();
    let value = aggregate(Type::named("Container"), vec![("items", vector)]);
    assert_eq!(
        render(
            &value,
            &FormatSpec {
                kind: FormatKind::Debug,
                ..FormatSpec::default()
            },
            &visit
        )
        .unwrap(),
        "Container { items: [Ok(Some((7,)))] }"
    );
}

#[test]
fn moved_fields_keep_their_placeholder_without_visiting_absent_storage() {
    let mut value = aggregate(
        Type::named("Pair"),
        vec![("first", integer(7)), ("second", integer(8))],
    );
    let moved = value.take_field(0).unwrap();
    let visits = Cell::new(0);
    let child =
        |view: DynamicValueRef<'_>, formatter: &mut fmt::Formatter<'_>, spec: &FormatSpec| {
            visits.set(visits.get() + 1);
            visit(view, formatter, spec)
        };
    assert_eq!(
        render(&value, &FormatSpec::default(), &child).unwrap(),
        "Pair { first: <moved>, second: 8 }"
    );
    assert_eq!(visits.get(), 1);
    assert_eq!(moved.with::<i32, _>(|value| *value).unwrap(), 7);
}

#[test]
fn structural_children_remain_borrowed_and_receive_only_content_options() {
    struct Payload(Rc<Cell<usize>>);
    impl Drop for Payload {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }
    let drops = Rc::new(Cell::new(0));
    let payload = DynamicValue::from_rust(
        DynamicLayout::of::<Payload>(Type::named("Payload")),
        Payload(drops.clone()),
    )
    .unwrap();
    let value = tuple(vec![payload]);
    let visits = Cell::new(0);
    let child =
        |view: DynamicValueRef<'_>, formatter: &mut fmt::Formatter<'_>, spec: &FormatSpec| {
            assert_eq!(
                spec,
                &FormatSpec {
                    kind: FormatKind::Debug,
                    alternate: true,
                    ..FormatSpec::default()
                }
            );
            view.with_rust::<Payload, _>(|payload| assert_eq!(payload.0.get(), 0))
                .unwrap();
            visits.set(visits.get() + 1);
            formatter.write_str("borrowed")
        };
    let spec = FormatSpec {
        fill: Some('*'),
        alignment: FormatAlignment::Right,
        sign_plus: true,
        alternate: true,
        zero_pad: true,
        width: Some(40),
        precision: Some(2),
        kind: FormatKind::Debug,
    };
    assert_eq!(render(&value, &spec, &child).unwrap(), "(borrowed,)");
    assert_eq!(visits.get(), 1);
    assert_eq!(drops.get(), 0);
    drop(value);
    assert_eq!(drops.get(), 1);
}

#[test]
fn unsupported_specs_are_rejected_before_visiting_structural_children() {
    let no_child = |_: DynamicValueRef<'_>,
                    _: &mut fmt::Formatter<'_>,
                    _: &FormatSpec|
     -> fmt::Result { panic!("rejected format must not visit fields") };
    for value in [
        tuple(vec![integer(7)]),
        array(vec![]),
        aggregate(Type::named("Point"), vec![("x", integer(7))]),
        variant("One", tuple(vec![integer(7)])),
    ] {
        for kind in [
            FormatKind::Binary,
            FormatKind::Octal,
            FormatKind::LowerHex,
            FormatKind::UpperHex,
            FormatKind::LowerExp,
            FormatKind::UpperExp,
        ] {
            assert!(
                render(
                    &value,
                    &FormatSpec {
                        kind,
                        ..FormatSpec::default()
                    },
                    &no_child
                )
                .unwrap_err()
                .contains("unsupported")
            );
        }
        assert!(
            render(
                &value,
                &FormatSpec {
                    precision: Some(1),
                    ..FormatSpec::default()
                },
                &no_child
            )
            .unwrap_err()
            .contains("precision is not supported")
        );
    }
}

#[test]
fn a_child_writer_failure_is_not_replaced_with_a_moved_placeholder() {
    let visits = Cell::new(0);
    let child = |_: DynamicValueRef<'_>, _: &mut fmt::Formatter<'_>, _: &FormatSpec| {
        visits.set(visits.get() + 1);
        Err(fmt::Error)
    };
    let value = tuple(vec![integer(7), integer(8)]);
    assert!(render(&value, &FormatSpec::default(), &child).is_err());
    assert_eq!(visits.get(), 1);
}
