use crate::{Type, Value, runtime_builtins::output::value, value::native_ops};
use rils_stdlib::native::bridge::{NativeOutput, OutputContext, OutputPlan};
use rils_stdlib::stdlib::{iterator::Iter, option::Option as NOption, result::Result as NResult};

#[test]
fn composite_outputs_preserve_types_across_empty_and_error_branches() {
    type Output = NOption<NResult<(i32, bool), String>>;
    for input in [
        Output::None,
        NOption::Some(NResult::Ok((i32::MIN, false))),
        NOption::Some(NResult::Err("error".into())),
    ] {
        let result = value(input).unwrap();
        assert_eq!(Type::of_value(&result), Some(Output::output_type()));
        assert!(!result.contains_reference());
    }
}

#[test]
fn generated_iterators_keep_declared_type_and_composite_items() {
    type Item = NOption<(i32, bool)>;
    let iterator = value(Iter::from_generator(
        [NOption::Some((42, true)), NOption::None].into_iter(),
    ))
    .unwrap();
    assert_eq!(Type::of_value(&iterator), Some(Iter::<Item>::output_type()));
    let Value::Native(object) = iterator else {
        panic!("native iterator")
    };
    for present in [true, true, false] {
        let output = object.call(native_ops::NEXT, &[]).unwrap().unwrap();
        assert_eq!(
            Type::of_value(&output),
            Some(Type::Option(Box::new(Item::output_type())))
        );
        assert_eq!(
            crate::value::dynamic_option::take_owned(output)
                .unwrap()
                .is_some(),
            present
        );
    }
}

#[test]
fn generators_share_the_option_layout_and_keep_independent_output_owners() {
    use crate::value::{DynamicObject, NativeObject, record_codec::NativeRecordCodec};
    use std::rc::Rc;

    fn poll(cursor: &NativeObject) -> DynamicObject {
        let Value::Dynamic(output) = cursor.call(native_ops::NEXT, &[]).unwrap().unwrap() else {
            panic!("expected a typed Option");
        };
        output
    }

    let [left, right] = [11i32, 22].map(|number| {
        let Value::Native(cursor) = value(Iter::from_generator(std::iter::once(number))).unwrap()
        else {
            panic!("expected a native cursor");
        };
        cursor
    });
    let first = poll(&left);
    let exhausted = poll(&left);
    let second = poll(&right);
    assert!(std::ptr::eq(first.descriptor(), exhausted.descriptor()));
    assert!(
        first
            .descriptor()
            .layout()
            .same_node(second.descriptor().layout())
    );
    assert!(!std::ptr::eq(first.descriptor(), second.descriptor()));
    assert!(!Rc::ptr_eq(
        &first.descriptor().metadata::<NativeRecordCodec>().unwrap(),
        &second.descriptor().metadata::<NativeRecordCodec>().unwrap(),
    ));
    for (output, expected) in [(first, Some(11)), (exhausted, None), (second, Some(22))] {
        let item = crate::value::dynamic_option::take_owned(Value::Dynamic(output)).unwrap();
        assert_eq!(
            item.map(|value| value.get_cloned::<i32>().unwrap()),
            expected
        );
    }
}

#[test]
fn generated_iterator_conversion_errors_are_propagated_lazily() {
    struct Failing;
    impl NativeOutput for Failing {
        fn output_type() -> Type {
            Type::I32
        }
        fn prepare(context: &impl OutputContext) -> Result<OutputPlan<Self>, String> {
            Ok(OutputPlan::new(
                context.layout(&Self::output_type())?,
                |_, _| Err("conversion failed".into()),
            ))
        }
    }
    let value = value(Iter::from_generator(std::iter::once(Failing))).unwrap();
    let Value::Native(object) = value else {
        panic!("native iterator")
    };
    assert_eq!(
        object.call(native_ops::NEXT, &[]).unwrap().unwrap_err(),
        "conversion failed"
    );
    let exhausted = object.call(native_ops::NEXT, &[]).unwrap().unwrap();
    assert!(
        crate::value::dynamic_option::take_owned(exhausted)
            .unwrap()
            .is_none()
    );
}

#[test]
fn reentrant_generator_advance_is_rejected_without_poisoning_the_cursor() {
    use std::{cell::RefCell, rc::Rc};

    let holder = Rc::new(RefCell::new(None::<crate::value::NativeObject>));
    let weak = Rc::downgrade(&holder);
    let failures = Rc::new(RefCell::new(Vec::new()));
    let observed = failures.clone();
    let input = Iter::from_generator([17i32, 42].into_iter().inspect(move |_| {
        let holder = weak.upgrade().expect("test retains the owner");
        let holder = holder.borrow();
        let iterator = holder
            .as_ref()
            .expect("generator is polled after publication");
        let error = iterator.call(native_ops::NEXT, &[]).unwrap().unwrap_err();
        observed.borrow_mut().push(error);
    }));
    let Value::Native(iterator) = value(input).unwrap() else {
        panic!("native iterator")
    };
    *holder.borrow_mut() = Some(iterator.clone());

    for expected in [Some(17), Some(42), None, None] {
        let output = iterator.call(native_ops::NEXT, &[]).unwrap().unwrap();
        let actual = crate::value::dynamic_option::take_owned(output)
            .unwrap()
            .map(|value| value.get_cloned::<i32>().unwrap());
        assert_eq!(actual, expected);
    }
    let errors = failures.borrow();
    assert_eq!(errors.len(), 2);
    assert!(
        errors
            .iter()
            .all(|error| error.contains("already accessed"))
    );
    drop(errors);
    holder.borrow_mut().take();
}

#[test]
fn failed_generator_conversion_drops_the_unconsumed_tail_once() {
    use std::{cell::Cell, rc::Rc};

    struct Failing(Rc<Cell<usize>>);
    impl Drop for Failing {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }
    impl NativeOutput for Failing {
        fn output_type() -> Type {
            Type::I32
        }
        fn prepare(context: &impl OutputContext) -> Result<OutputPlan<Self>, String> {
            Ok(OutputPlan::new(
                context.layout(&Self::output_type())?,
                |_, _| Err("conversion failed".into()),
            ))
        }
    }

    let drops = Rc::new(Cell::new(0));
    let input = Iter::from_generator(
        (0..3)
            .map(|_| Failing(drops.clone()))
            .collect::<Vec<_>>()
            .into_iter(),
    );
    let Value::Native(iterator) = value(input).unwrap() else {
        panic!("native iterator")
    };
    assert_eq!(drops.get(), 0);
    assert_eq!(
        iterator.call(native_ops::NEXT, &[]).unwrap().unwrap_err(),
        "conversion failed"
    );
    assert_eq!(drops.get(), 1);
    drop(iterator);
    assert_eq!(drops.get(), 3);
}

#[test]
fn nested_iterator_returns_keep_their_registration_and_remain_lazy() {
    use std::{cell::Cell, rc::Rc};
    let polls = Rc::new(Cell::new(0));
    let counter = polls.clone();
    let inner = Iter::from_generator(
        [17_i32, 42]
            .into_iter()
            .inspect(move |_| counter.set(counter.get() + 1)),
    );
    let output = value(NOption::Some(Iter::from_generator(std::iter::once(inner)))).unwrap();
    assert_eq!(polls.get(), 0);
    let outer = crate::value::dynamic_option::take_owned(output)
        .unwrap()
        .unwrap();
    let Value::Native(outer) = outer else {
        panic!("outer native iterator")
    };
    let item = outer.call(native_ops::NEXT, &[]).unwrap().unwrap();
    assert_eq!(polls.get(), 0);
    let inner = crate::value::dynamic_option::take_owned(item)
        .unwrap()
        .unwrap();
    assert_eq!(Type::of_value(&inner), Some(Iter::<i32>::output_type()));
    let Value::Native(inner) = inner else {
        panic!("inner native iterator")
    };
    for expected in [Some(17), Some(42), None, None] {
        let item = inner.call(native_ops::NEXT, &[]).unwrap().unwrap();
        let actual = crate::value::dynamic_option::take_owned(item)
            .unwrap()
            .map(|value| value.get_cloned::<i32>().unwrap());
        assert_eq!(actual, expected);
    }
    assert_eq!(polls.get(), 2);
}

#[test]
fn dropping_a_partial_generator_drops_each_non_clone_input_once() {
    use std::{cell::Cell, rc::Rc};
    struct Tracked(Rc<Cell<usize>>);
    impl Drop for Tracked {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }
    impl NativeOutput for Tracked {
        fn output_type() -> Type {
            Type::I32
        }
        fn prepare(context: &impl OutputContext) -> Result<OutputPlan<Self>, String> {
            let item = context.plan::<i32>()?;
            Ok(OutputPlan::new(item.layout()?, move |value, _| {
                drop(value);
                item.encode(42)
            }))
        }
    }
    let drops = Rc::new(Cell::new(0));
    let input = Iter::from_generator(
        (0..3)
            .map(|_| Tracked(drops.clone()))
            .collect::<Vec<_>>()
            .into_iter(),
    );
    let output = value(NOption::Some((input, true))).unwrap();
    assert_eq!(drops.get(), 0);
    let pair = crate::value::dynamic_option::take_owned(output)
        .unwrap()
        .unwrap();
    drop(pair);
    assert_eq!(drops.get(), 3);

    let input =
        Iter::from_generator(vec![Tracked(drops.clone()), Tracked(drops.clone())].into_iter());
    let Value::Native(iterator) = value(input).unwrap() else {
        panic!("native iterator")
    };
    let _ = iterator.call(native_ops::NEXT, &[]).unwrap().unwrap();
    assert_eq!(drops.get(), 4);
    drop(iterator);
    assert_eq!(drops.get(), 5);
}

#[test]
fn plans_are_cached_per_rust_type_and_invalid_encoders_are_rejected() {
    let bridge = super::StandardBridge::new();
    let first = bridge.plan::<NOption<(i32, bool)>>().unwrap();
    let second = bridge.plan::<NOption<(i32, bool)>>().unwrap();
    assert!(first.same_plan(&second));
    let invalid = OutputPlan::new(first.layout().unwrap(), |_: (), _| {
        rils_value::DynamicValue::from_rust(rils_value::DynamicLayout::of::<bool>(Type::Bool), true)
    });
    assert!(
        invalid
            .encode(())
            .err()
            .unwrap()
            .contains("conflicting layout")
    );
}

#[test]
fn prematurely_using_an_unfinished_plan_fails_without_poisoning_the_cache() {
    struct Recursive;
    impl NativeOutput for Recursive {
        fn output_type() -> Type {
            Type::I32
        }
        fn prepare(context: &impl OutputContext) -> Result<OutputPlan<Self>, String> {
            let plan = context.plan::<Self>()?;
            Ok(OutputPlan::new(plan.layout()?, move |value, _| {
                plan.encode(value)
            }))
        }
    }
    let bridge = super::StandardBridge::new();
    for _ in 0..2 {
        let error = bridge.plan::<Recursive>().err().unwrap();
        assert!(error.contains("native output plan is not ready"));
    }
    assert!(bridge.plan::<i32>().is_ok());
}
