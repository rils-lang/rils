use std::{fmt, rc::Rc};

use rils_stdlib::{
    Type,
    host_value::RilsHostType,
    native::bridge::{NativeBridge, NativeOutput},
};
use rils_value::{DynamicLayout, DynamicValue};

#[path = "fixtures/native_free_functions.rs"]
mod fixture;

struct BoundaryValue(DynamicValue);

impl fmt::Display for BoundaryValue {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0
            .view()
            .with_rust::<i32, _>(|value| write!(formatter, "{value}"))
            .map_err(|_| fmt::Error)?
    }
}

struct Bridge;

impl NativeBridge for Bridge {
    type Value = BoundaryValue;
    fn input<T: RilsHostType + Clone>(&self, value: &Self::Value) -> Result<T, String> {
        T::with_composed_ref(value.0.view(), Clone::clone)
    }
    fn output<T: NativeOutput>(&self, value: T) -> Result<Self::Value, String> {
        value
            .into_native(layout(&T::output_type()))
            .map(BoundaryValue)
    }
}

fn layout(ty: &Type) -> Rc<DynamicLayout> {
    if ty == &Type::String {
        return DynamicLayout::of::<rils_stdlib::stdlib::string::String>(ty.clone());
    }
    if ty == &<i32 as NativeOutput>::output_type() {
        return DynamicLayout::of::<i32>(ty.clone());
    }
    if ty == &fixture::Parcel::<i32>::output_type() {
        return DynamicLayout::record(
            ty.clone(),
            vec![
                ("number".into(), layout(&i32::output_type())),
                ("label".into(), layout(&Type::String)),
            ],
        )
        .unwrap();
    }
    if ty == &fixture::Reply::<i32>::output_type() {
        return DynamicLayout::named_variant(
            ty.clone(),
            vec![
                ("Empty".into(), DynamicLayout::of::<()>(Type::Unit)),
                (
                    "One".into(),
                    DynamicLayout::aggregate(
                        Type::Tuple(vec![i32::output_type()]),
                        vec![("0".into(), layout(&i32::output_type()))],
                    )
                    .unwrap(),
                ),
                (
                    "Named".into(),
                    DynamicLayout::aggregate(
                        Type::Tuple(vec![i32::output_type(), Type::String]),
                        vec![
                            ("value".into(), layout(&i32::output_type())),
                            ("label".into(), layout(&Type::String)),
                        ],
                    )
                    .unwrap(),
                ),
            ],
        )
        .unwrap();
    }
    panic!("unexpected type: {ty}");
}

#[test]
fn generic_record_and_all_enum_shapes_execute_the_same_rust_function_body() {
    let result = fixture::__rils_bridge_parcel(
        &Bridge,
        &[
            Bridge.output(41_i32).unwrap(),
            Bridge.output("owned".to_owned()).unwrap(),
        ],
    )
    .unwrap();
    let mut result = result.0;
    assert_eq!(
        result.take_field(0).unwrap().into_rust::<i32>().ok(),
        Some(42)
    );
    let label = result
        .take_field(1)
        .unwrap()
        .into_rust::<rils_stdlib::stdlib::string::String>()
        .ok()
        .unwrap();
    assert_eq!(label.as_ref(), "owned");
    for index in 0..3 {
        let result =
            fixture::__rils_bridge_reply(&Bridge, &[Bridge.output(index).unwrap()]).unwrap();
        let (tag, mut payload) = result.0.take_variant().unwrap();
        assert_eq!(tag, index as usize);
        if index > 0 {
            assert_eq!(
                payload.take_field(0).unwrap().into_rust::<i32>().ok(),
                Some(42)
            );
        }
    }
}

#[test]
fn variadic_and_generic_display_inputs_use_the_common_bridge() {
    let output =
        fixture::__rils_bridge_arguments(&Bridge, &[Bridge.output(41_i32).unwrap()]).unwrap();
    assert_eq!(output.0.into_rust::<i32>().ok(), Some(42));
    let result =
        fixture::__rils_bridge_display(&Bridge, &[Bridge.output(42_i32).unwrap()]).unwrap();
    assert_eq!(
        result
            .0
            .into_rust::<rils_stdlib::stdlib::string::String>()
            .ok()
            .unwrap()
            .as_ref(),
        "<42>"
    );
    for (inputs, expected) in [(vec![], ""), (vec!["a", "b"], "ab")] {
        let inputs = inputs
            .into_iter()
            .map(|text| Bridge.output(text.to_owned()).unwrap())
            .collect::<Vec<_>>();
        let result = fixture::__rils_bridge_concatenate(&Bridge, &inputs).unwrap();
        assert_eq!(
            result
                .0
                .into_rust::<rils_stdlib::stdlib::string::String>()
                .ok()
                .unwrap()
                .as_ref(),
            expected
        );
    }
    assert!(fixture::__rils_bridge_reply(&Bridge, &[]).is_err());
    assert!(
        fixture::__rils_bridge_reply(&Bridge, &[Bridge.output("wrong type".to_owned()).unwrap()])
            .is_err()
    );
    assert!(
        fixture::Reply::<i32>::Empty
            .into_native(layout(&Type::String))
            .is_err()
    );
}

#[test]
fn structural_output_moves_non_clone_payloads_and_drops_partial_conversions() {
    use std::cell::Cell;
    struct Tracked(Rc<Cell<usize>>);
    impl Drop for Tracked {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }
    impl NativeOutput for Tracked {
        fn output_type() -> Type {
            Type::named("Tracked")
        }
        fn into_native(self, layout: Rc<DynamicLayout>) -> Result<DynamicValue, String> {
            DynamicValue::from_rust(layout, self)
        }
    }
    for invalid in [false, true] {
        let drops = Rc::new(Cell::new(0));
        let output = fixture::Parcel {
            number: Tracked(drops.clone()),
            label: "owned".to_owned().into(),
        };
        let layout = DynamicLayout::record(
            fixture::Parcel::<Tracked>::output_type(),
            vec![
                (
                    "number".into(),
                    DynamicLayout::of::<Tracked>(Tracked::output_type()),
                ),
                (
                    "label".into(),
                    if invalid {
                        DynamicLayout::of::<bool>(Type::Bool)
                    } else {
                        layout(&Type::String)
                    },
                ),
            ],
        )
        .unwrap();
        let result = output.into_native(layout);
        assert_eq!(result.is_err(), invalid);
        assert_eq!(drops.get(), usize::from(invalid));
        drop(result);
        assert_eq!(drops.get(), 1);
    }
}
