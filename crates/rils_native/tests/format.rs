use std::{
    cell::{Cell, RefCell},
    fmt,
    rc::Rc,
};

use rils_native::{FormatRegistration, LeafFormatPolicy, NativeRegistry};
use rils_syntax::{
    Type,
    format::{FormatAlignment, FormatKind, FormatSpec},
};
use rils_value::{
    DynamicLayout, DynamicValue, DynamicValueRef, NativeLeafRef, NativeObject, NativeType,
};

struct Probe {
    drops: Rc<Cell<usize>>,
    specs: Rc<RefCell<Vec<FormatSpec>>>,
}
impl fmt::Display for Probe {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("display")
    }
}
impl fmt::Debug for Probe {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(if formatter.alternate() {
            "alternate"
        } else {
            "debug"
        })
    }
}
impl Drop for Probe {
    fn drop(&mut self) {
        self.drops.set(self.drops.get() + 1);
    }
}

static REGISTRY: NativeRegistry =
    NativeRegistry::new(&[], &[]).with_formats(&[FormatRegistration::of::<Probe>()]);

struct RenderView<'a>(&'a NativeRegistry, &'a DynamicValue, &'a FormatSpec);
impl fmt::Display for RenderView<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0
            .format_view(&self.1.view(), formatter, self.2, &no_child)
            .expect("registered value")
            .map_err(|_| fmt::Error)?
    }
}
struct RenderLeaf<'a>(&'a NativeRegistry, NativeLeafRef<'a>, &'a FormatSpec);
impl fmt::Display for RenderLeaf<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0
            .format_leaf(&self.1, formatter, self.2)
            .expect("registered leaf")
            .map_err(|_| fmt::Error)?
    }
}

#[test]
fn formatting_borrows_non_clone_native_and_composed_payloads_and_preserves_modes() {
    let drops = Rc::new(Cell::new(0));
    let probe = || Probe {
        drops: drops.clone(),
        specs: Default::default(),
    };
    let object = NativeObject::new(
        Rc::new(NativeType::<()>::new::<Probe>(Type::named("Probe"))),
        probe(),
    )
    .unwrap();
    let value =
        DynamicValue::from_rust(DynamicLayout::of::<Probe>(Type::named("Probe")), probe()).unwrap();
    for (kind, alternate, expected) in [
        (FormatKind::Display, false, "display"),
        (FormatKind::Debug, false, "debug"),
        (FormatKind::Debug, true, "alternate"),
    ] {
        let spec = FormatSpec {
            kind,
            alternate,
            ..Default::default()
        };
        assert_eq!(
            format!("{}", RenderView(&REGISTRY, &value, &spec)),
            expected
        );
        assert_eq!(
            REGISTRY.render_view(&value.view(), &spec, &no_child),
            Some(Ok(expected.into()))
        );
        object
            .with_leaf(|leaf| {
                assert_eq!(
                    REGISTRY.render_leaf(&leaf, &spec),
                    Some(Ok(expected.into()))
                );
                assert_eq!(format!("{}", RenderLeaf(&REGISTRY, leaf, &spec)), expected);
            })
            .unwrap();
    }
    assert_eq!(drops.get(), 0);
    drop((object, value));
    assert_eq!(drops.get(), 2);
}

struct Wrapper(Probe);
impl AsRef<Probe> for Wrapper {
    fn as_ref(&self) -> &Probe {
        &self.0
    }
}
struct RecordingPolicy;
impl LeafFormatPolicy<Probe> for RecordingPolicy {
    fn format(
        value: &Probe,
        formatter: &mut fmt::Formatter<'_>,
        spec: &FormatSpec,
    ) -> Result<fmt::Result, String> {
        value.specs.borrow_mut().push(spec.clone());
        Ok(formatter.write_str("policy"))
    }
}
static PROJECTED: NativeRegistry =
    NativeRegistry::new(&[], &[]).with_formats(&[FormatRegistration::projected::<
        Wrapper,
        Probe,
        RecordingPolicy,
    >()]);

fn complete_spec() -> FormatSpec {
    FormatSpec {
        fill: Some('·'),
        alignment: FormatAlignment::Center,
        sign_plus: true,
        alternate: true,
        zero_pad: true,
        width: Some(17),
        precision: Some(3),
        kind: FormatKind::UpperHex,
    }
}

#[test]
fn projected_wrapper_and_raw_payload_receive_the_complete_same_spec_without_cloning() {
    let drops = Rc::new(Cell::new(0));
    let seen = Rc::new(RefCell::new(Vec::new()));
    let probe = || Probe {
        drops: drops.clone(),
        specs: seen.clone(),
    };
    let wrapped = Wrapper(probe());
    let raw = probe();
    let dynamic_wrapped = DynamicValue::from_rust(
        DynamicLayout::of::<Wrapper>(Type::named("Probe")),
        Wrapper(probe()),
    )
    .unwrap();
    let dynamic_raw =
        DynamicValue::from_rust(DynamicLayout::of::<Probe>(Type::named("Probe")), probe()).unwrap();
    let spec = complete_spec();
    for leaf in [
        NativeLeafRef::from_rust(&wrapped, Type::named("Probe")),
        NativeLeafRef::from_rust(&raw, Type::named("Probe")),
    ] {
        assert_eq!(
            PROJECTED.render_leaf(&leaf, &spec),
            Some(Ok("policy".into()))
        );
        assert_eq!(format!("{}", RenderLeaf(&PROJECTED, leaf, &spec)), "policy");
    }
    for value in [&dynamic_wrapped, &dynamic_raw] {
        assert_eq!(
            PROJECTED.render_view(&value.view(), &spec, &no_child),
            Some(Ok("policy".into()))
        );
        assert_eq!(
            format!("{}", RenderView(&PROJECTED, value, &spec)),
            "policy"
        );
    }
    assert_eq!(*seen.borrow(), vec![spec; 8]);
    assert_eq!(drops.get(), 0);
    drop((wrapped, raw, dynamic_wrapped, dynamic_raw));
    assert_eq!(drops.get(), 4);
}

#[test]
fn registered_composed_formatter_passes_the_complete_spec_to_its_borrowed_child() {
    fn format_record(
        view: &DynamicValueRef<'_>,
        formatter: &mut fmt::Formatter<'_>,
        spec: &FormatSpec,
        child: rils_native::FormatChild<'_>,
    ) -> Result<fmt::Result, String> {
        Ok(child(view.field(0)?, formatter, spec))
    }
    fn format_child(
        view: DynamicValueRef<'_>,
        formatter: &mut fmt::Formatter<'_>,
        spec: &FormatSpec,
    ) -> fmt::Result {
        PROJECTED
            .format_view(&view, formatter, spec, &no_child)
            .unwrap()
            .map_err(|_| fmt::Error)?
    }
    static RECORDS: NativeRegistry =
        NativeRegistry::new(&[], &[]).with_formats(&[FormatRegistration::view(
            |layout| layout.rils_type() == &Type::named("Record"),
            format_record,
        )]);
    let drops = Rc::new(Cell::new(0));
    let seen = Rc::new(RefCell::new(Vec::new()));
    let leaf_layout = DynamicLayout::of::<Probe>(Type::named("Probe"));
    let layout = DynamicLayout::record(
        Type::named("Record"),
        vec![("field".into(), leaf_layout.clone())],
    )
    .unwrap();
    let value = DynamicValue::record(
        layout,
        vec![
            DynamicValue::from_rust(
                leaf_layout,
                Probe {
                    drops: drops.clone(),
                    specs: seen.clone(),
                },
            )
            .unwrap(),
        ],
    )
    .unwrap();
    let spec = complete_spec();
    assert_eq!(
        RECORDS.render_view(&value.view(), &spec, &format_child),
        Some(Ok("policy".into()))
    );
    assert_eq!(*seen.borrow(), vec![spec]);
    assert_eq!(drops.get(), 0);
    drop(value);
    assert_eq!(drops.get(), 1);
}

#[test]
fn registrations_reject_different_physical_types_and_unregistered_payloads() {
    for registry in [&REGISTRY, &PROJECTED] {
        for ty in [Type::named("Probe"), Type::named("Unregistered")] {
            let value =
                DynamicValue::from_rust(DynamicLayout::copy_of::<i32>(ty.clone()), 42i32).unwrap();
            assert_eq!(
                registry.render_view(&value.view(), &FormatSpec::default(), &no_child),
                None
            );
            assert_eq!(
                registry.render_leaf(
                    &NativeLeafRef::from_rust(&42i32, ty),
                    &FormatSpec::default()
                ),
                None
            );
        }
    }
}

#[test]
fn type_constrained_registration_does_not_override_another_nominal_identity() {
    static INTEGERS: NativeRegistry = NativeRegistry::new(&[], &[])
        .with_formats(&[FormatRegistration::of::<i32>().with_type(|ty| ty == &Type::I32)]);
    for (ty, expected) in [
        (Type::I32, Some(Ok("42".into()))),
        (Type::named("OtherInteger"), None),
    ] {
        let value =
            DynamicValue::from_rust(DynamicLayout::copy_of::<i32>(ty.clone()), 42i32).unwrap();
        assert_eq!(
            INTEGERS.render_view(&value.view(), &FormatSpec::default(), &no_child),
            expected
        );
        assert_eq!(
            INTEGERS.render_leaf(
                &NativeLeafRef::from_rust(&42i32, ty),
                &FormatSpec::default()
            ),
            expected
        );
    }
}

enum Failure {
    Policy,
    Formatter,
}
struct FailingPolicy;
impl LeafFormatPolicy<Failure> for FailingPolicy {
    fn format(
        value: &Failure,
        formatter: &mut fmt::Formatter<'_>,
        _: &FormatSpec,
    ) -> Result<fmt::Result, String> {
        formatter.write_str("partial output").unwrap();
        match value {
            Failure::Policy => Err("policy rejected the value".into()),
            Failure::Formatter => Ok(Err(fmt::Error)),
        }
    }
}

#[test]
fn render_returns_policy_and_formatter_errors_instead_of_panicking_or_partial_output() {
    static FAILURES: NativeRegistry = NativeRegistry::new(&[], &[])
        .with_formats(&[FormatRegistration::leaf::<Failure, FailingPolicy>()]);
    for (failure, expected) in [
        (Failure::Policy, "policy rejected the value"),
        (Failure::Formatter, "native formatting failed"),
    ] {
        let value = DynamicValue::from_rust(
            DynamicLayout::of::<Failure>(Type::named("Failure")),
            failure,
        )
        .unwrap();
        let view = value.view();
        assert_eq!(
            FAILURES.render_view(&view, &FormatSpec::default(), &no_child),
            Some(Err(expected.into()))
        );
        assert_eq!(
            FAILURES.render_leaf(&view.leaf().unwrap(), &FormatSpec::default()),
            Some(Err(expected.into()))
        );
    }
}

#[test]
fn default_registration_reports_unsupported_kinds_and_precision() {
    let drops = Rc::new(Cell::new(0));
    let probe = Probe {
        drops: drops.clone(),
        specs: Default::default(),
    };
    let leaf = NativeLeafRef::from_rust(&probe, Type::named("Probe"));
    for spec in [
        FormatSpec {
            kind: FormatKind::Binary,
            ..Default::default()
        },
        FormatSpec {
            precision: Some(2),
            ..Default::default()
        },
    ] {
        assert!(REGISTRY.render_leaf(&leaf, &spec).unwrap().is_err());
    }
    assert_eq!(drops.get(), 0);
    drop(leaf);
    drop(probe);
    assert_eq!(drops.get(), 1);
}

fn no_child(_: DynamicValueRef<'_>, _: &mut fmt::Formatter<'_>, _: &FormatSpec) -> fmt::Result {
    unreachable!("leaf has no children")
}
