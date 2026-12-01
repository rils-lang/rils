use std::{cell::Cell, fmt, rc::Rc};

use rils_native::FormatChild;
use rils_stdlib::native;
use rils_syntax::{
    Type,
    format::{FormatAlignment, FormatKind, FormatSpec},
};
use rils_value::{DynamicLayout, DynamicValue, DynamicValueRef};

struct Format<'a> {
    view: DynamicValueRef<'a>,
    spec: FormatSpec,
    child: FormatChild<'a>,
}

impl fmt::Display for Format<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        native::registry()
            .format_view(&self.view, formatter, &self.spec, self.child)
            .expect("sum formatting must be collected from its standard-library declaration")
            .map_err(|_| fmt::Error)?
    }
}

#[derive(Default)]
struct Observed {
    visits: Cell<usize>,
    drops: Cell<usize>,
}

// Deliberately neither Copy nor Clone: formatting must visit the original storage.
struct Payload(Rc<Observed>);

impl Drop for Payload {
    fn drop(&mut self) {
        self.0.drops.set(self.0.drops.get() + 1);
    }
}

struct Inactive;

fn inactive() -> Rc<DynamicLayout> {
    DynamicLayout::of::<Inactive>(Type::named("Inactive"))
}

fn visit(
    view: DynamicValueRef<'_>,
    formatter: &mut fmt::Formatter<'_>,
    spec: &FormatSpec,
) -> fmt::Result {
    assert_eq!(spec.fill, None);
    assert_eq!(spec.alignment, FormatAlignment::Unspecified);
    assert!(!spec.sign_plus);
    assert!(!spec.zero_pad);
    assert_eq!(spec.width, None);
    assert_eq!(spec.precision, None);
    if let Some(result) = native::registry().format_view(&view, formatter, spec, &visit) {
        return result.map_err(|_| fmt::Error)?;
    }
    // Accessing an absent or inactive alternative reaches the wrong Rust type
    // and fails here rather than silently accepting an extra visit.
    view.with_rust::<Payload, _>(|payload| {
        payload.0.visits.set(payload.0.visits.get() + 1);
        if spec.alternate {
            formatter.write_str("alternate-")?;
        }
        formatter.write_str(if spec.kind == FormatKind::Debug {
            "debug"
        } else {
            "display"
        })
    })
    .expect("only the initialized payload may be visited")
}

fn present(item: DynamicValue) -> DynamicValue {
    DynamicValue::some(DynamicLayout::option(item.layout_handle()).unwrap(), item).unwrap()
}

fn selected(index: usize, item: DynamicValue) -> DynamicValue {
    let mut alternatives = vec![inactive(), inactive()];
    alternatives[index] = item.layout_handle();
    let ty = Type::Result(
        Box::new(alternatives[0].rils_type().clone()),
        Box::new(alternatives[1].rils_type().clone()),
    );
    DynamicValue::variant(
        DynamicLayout::variant(ty, alternatives).unwrap(),
        index,
        item,
    )
    .unwrap()
}

fn vector(item: DynamicValue) -> DynamicValue {
    DynamicValue::sequence(
        DynamicLayout::sequence::<rils_stdlib::storage::Contiguous>(
            Type::Named {
                name: "Vec".into(),
                arguments: vec![item.descriptor().rils_type().clone()],
            },
            item.layout_handle(),
        ),
        vec![item],
    )
    .unwrap()
}

#[test]
fn registered_sums_visit_only_the_active_non_clone_payload() {
    type Wrap = fn(DynamicValue) -> DynamicValue;
    for (wrap, expected) in [
        (present as Wrap, "Some(payload)"),
        (|item| selected(0, item), "Ok(payload)"),
        (|item| selected(1, item), "Err(payload)"),
        (|item| present(selected(1, item)), "Some(Err(payload))"),
        (|item| selected(0, present(item)), "Ok(Some(payload))"),
        (vector, "[payload]"),
        (|item| present(vector(item)), "Some([payload])"),
    ] {
        let observed = Rc::new(Observed::default());
        let item = DynamicValue::from_rust(
            DynamicLayout::of::<Payload>(Type::named("Payload")),
            Payload(observed.clone()),
        )
        .unwrap();
        let value = wrap(item);
        for (kind, spelling) in [
            (FormatKind::Display, "display"),
            (FormatKind::Debug, "debug"),
        ] {
            let rendered = Format {
                view: value.view(),
                spec: FormatSpec {
                    kind,
                    ..FormatSpec::default()
                },
                child: &visit,
            }
            .to_string();
            assert_eq!(rendered, expected.replace("payload", spelling));
            assert_eq!(observed.drops.get(), 0);
        }
        assert_eq!(observed.visits.get(), 2);
        drop(value);
        assert_eq!(observed.drops.get(), 1);
    }
}

#[test]
fn registered_none_does_not_visit_uninitialized_storage() {
    for (wrap, expected) in [
        (
            std::convert::identity as fn(DynamicValue) -> DynamicValue,
            "None",
        ),
        (present, "Some(None)"),
        (|item| selected(0, item), "Ok(None)"),
        (|item| selected(1, item), "Err(None)"),
    ] {
        let value = wrap(DynamicValue::none(DynamicLayout::option(inactive()).unwrap()).unwrap());
        for kind in [FormatKind::Display, FormatKind::Debug] {
            assert_eq!(
                Format {
                    view: value.view(),
                    spec: FormatSpec {
                        kind,
                        ..FormatSpec::default()
                    },
                    child: &visit,
                }
                .to_string(),
                expected,
            );
        }
    }
}

#[test]
fn composed_formats_forward_only_kind_and_alternate_to_children() {
    type Wrap = fn(DynamicValue) -> DynamicValue;
    for (wrap, expected) in [
        (present as Wrap, "Some(payload)"),
        (|item| selected(0, item), "Ok(payload)"),
        (|item| selected(1, item), "Err(payload)"),
        (vector, "[payload]"),
        (
            |item| present(vector(selected(0, item))),
            "Some([Ok(payload)])",
        ),
    ] {
        let observed = Rc::new(Observed::default());
        let item = DynamicValue::from_rust(
            DynamicLayout::of::<Payload>(Type::named("Payload")),
            Payload(observed.clone()),
        )
        .unwrap();
        let value = wrap(item);
        for (kind, spelling) in [
            (FormatKind::Display, "alternate-display"),
            (FormatKind::Debug, "alternate-debug"),
        ] {
            let rendered = Format {
                view: value.view(),
                spec: FormatSpec {
                    fill: Some('*'),
                    alignment: FormatAlignment::Right,
                    sign_plus: true,
                    alternate: true,
                    zero_pad: true,
                    width: Some(40),
                    precision: (kind == FormatKind::Debug).then_some(1),
                    kind,
                },
                child: &visit,
            }
            .to_string();
            assert_eq!(rendered, expected.replace("payload", spelling));
        }
        assert_eq!(observed.visits.get(), 2);
    }
}

struct Rejected<'a> {
    view: DynamicValueRef<'a>,
    spec: FormatSpec,
}

impl fmt::Display for Rejected<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fn no_child(
            _: DynamicValueRef<'_>,
            _: &mut fmt::Formatter<'_>,
            _: &FormatSpec,
        ) -> fmt::Result {
            panic!("unsupported formatting must fail before visiting children")
        }
        let Some(Err(error)) =
            native::registry().format_view(&self.view, formatter, &self.spec, &no_child)
        else {
            panic!("registered composed format must reject this spec")
        };
        formatter.write_str(&error)
    }
}

#[test]
fn composed_formats_reject_numeric_kinds_and_display_precision() {
    let none = || DynamicValue::none(DynamicLayout::option(inactive()).unwrap()).unwrap();
    for value in [
        none(),
        selected(0, none()),
        selected(1, none()),
        vector(none()),
    ] {
        for kind in [
            FormatKind::Binary,
            FormatKind::Octal,
            FormatKind::LowerHex,
            FormatKind::UpperHex,
            FormatKind::LowerExp,
            FormatKind::UpperExp,
        ] {
            let error = Rejected {
                view: value.view(),
                spec: FormatSpec {
                    kind,
                    ..FormatSpec::default()
                },
            }
            .to_string();
            assert!(error.contains("unsupported"), "{error}");
        }
        let error = Rejected {
            view: value.view(),
            spec: FormatSpec {
                precision: Some(1),
                ..FormatSpec::default()
            },
        }
        .to_string();
        assert!(error.contains("precision is not supported"), "{error}");
    }
}
