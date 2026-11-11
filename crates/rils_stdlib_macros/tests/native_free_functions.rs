use std::{fmt, rc::Rc};

use rils_stdlib::{
    Type,
    host_value::RilsHostType,
    native::bridge::{
        NativeBridge, NativeGenerator, NativeOutput, OutputContext, OutputPlan, OutputRef,
    },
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
        self.plan::<T>()?.encode(value).map(BoundaryValue)
    }
}

impl OutputContext for Bridge {
    fn layout(&self, ty: &Type) -> Result<Rc<DynamicLayout>, String> {
        Ok(layout(ty))
    }
    fn plan<T: NativeOutput>(&self) -> Result<OutputRef<T>, String> {
        Ok(T::prepare(self)?.into())
    }
    fn generator_plan(&self, _: Type, _: Type) -> Result<OutputPlan<NativeGenerator>, String> {
        Err("fixture generator unavailable".into())
    }
}

struct CustomLayouts(Vec<Rc<DynamicLayout>>);
impl OutputContext for CustomLayouts {
    fn layout(&self, ty: &Type) -> Result<Rc<DynamicLayout>, String> {
        Ok(self
            .0
            .iter()
            .find(|layout| layout.rils_type() == ty)
            .cloned()
            .unwrap_or_else(|| layout(ty)))
    }
    fn plan<T: NativeOutput>(&self) -> Result<OutputRef<T>, String> {
        Ok(T::prepare(self)?.into())
    }
    fn generator_plan(&self, _: Type, _: Type) -> Result<OutputPlan<NativeGenerator>, String> {
        Err("fixture generator unavailable".into())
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
        rils_stdlib::native::bridge::check_type::<fixture::Reply<i32>>(&layout(&Type::String))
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
        fn prepare(context: &impl OutputContext) -> Result<OutputPlan<Self>, String> {
            Ok(OutputPlan::new(
                context.layout(&Self::output_type())?,
                |value, layout| DynamicValue::from_rust(layout, value),
            ))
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
        let context = CustomLayouts(vec![layout.field_layout(0).unwrap(), layout]);
        let result = context
            .plan::<fixture::Parcel<Tracked>>()
            .unwrap()
            .encode(output);
        assert_eq!(result.is_err(), invalid);
        assert_eq!(drops.get(), usize::from(invalid));
        drop(result);
        assert_eq!(drops.get(), 1);
    }
}

#[test]
fn derived_record_and_enum_prepare_nested_generators_before_their_layouts() {
    use rils_stdlib::stdlib::iterator::Iter;
    use std::{cell::RefCell, collections::HashMap};
    type Record = fixture::Parcel<Iter<i32>>;
    type Output = fixture::Reply<Record>;

    #[derive(Default)]
    struct Context(RefCell<HashMap<Type, Rc<DynamicLayout>>>);
    impl OutputContext for Context {
        fn layout(&self, ty: &Type) -> Result<Rc<DynamicLayout>, String> {
            if ty == &Record::output_type() || ty == &Output::output_type() {
                return self
                    .0
                    .borrow()
                    .get(ty)
                    .cloned()
                    .ok_or_else(|| "generator must be prepared before its containers".into());
            }
            Bridge.layout(ty)
        }
        fn plan<T: NativeOutput>(&self) -> Result<OutputRef<T>, String> {
            Ok(T::prepare(self)?.into())
        }
        fn generator_plan(
            &self,
            ty: Type,
            item: Type,
        ) -> Result<OutputPlan<NativeGenerator>, String> {
            assert_eq!(item, Type::I32);
            let generator = DynamicLayout::of::<NativeGenerator>(ty);
            let record = DynamicLayout::record(
                Record::output_type(),
                vec![
                    ("number".into(), generator.clone()),
                    ("label".into(), layout(&Type::String)),
                ],
            )?;
            let output = DynamicLayout::named_variant(
                Output::output_type(),
                vec![
                    ("Empty".into(), DynamicLayout::of::<()>(Type::Unit)),
                    (
                        "One".into(),
                        DynamicLayout::aggregate(
                            Type::Tuple(vec![Record::output_type()]),
                            vec![("0".into(), record.clone())],
                        )?,
                    ),
                    (
                        "Named".into(),
                        DynamicLayout::aggregate(
                            Type::Tuple(vec![Record::output_type(), Type::String]),
                            vec![
                                ("value".into(), record.clone()),
                                ("label".into(), layout(&Type::String)),
                            ],
                        )?,
                    ),
                ],
            )?;
            self.0.borrow_mut().insert(Record::output_type(), record);
            self.0.borrow_mut().insert(Output::output_type(), output);
            Ok(OutputPlan::new(generator, |values, layout| {
                DynamicValue::from_rust(layout, values)
            }))
        }
    }

    let polls = Rc::new(std::cell::Cell::new(0));
    let counter = polls.clone();
    let input = Output::One(fixture::Parcel {
        number: Iter::from_generator(std::iter::once(42_i32).inspect(move |_| {
            counter.set(counter.get() + 1);
        })),
        label: "nested".to_owned().into(),
    });
    let output = Context::default()
        .plan::<Output>()
        .unwrap()
        .encode(input)
        .unwrap();
    assert_eq!(polls.get(), 0);
    assert_eq!(output.descriptor().rils_type(), &Output::output_type());
    let (_, mut payload) = output.take_variant().unwrap();
    let mut record = payload.take_field(0).unwrap();
    let mut generator = record
        .take_field(0)
        .unwrap()
        .into_rust::<NativeGenerator>()
        .ok()
        .unwrap();
    assert_eq!(
        generator.next().unwrap().unwrap().into_rust::<i32>().ok(),
        Some(42)
    );
    assert_eq!(polls.get(), 1);
    assert!(generator.next().is_none());
}
