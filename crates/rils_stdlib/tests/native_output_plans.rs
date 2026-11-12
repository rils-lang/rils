use rils_stdlib::{
    Type,
    native::bridge::{
        NativeGenerator, NativeOutput, OutputContext, OutputPlan, OutputPlans, OutputRef,
    },
};
use rils_value::{DynamicLayout, DynamicValue};
use std::{
    cell::{Cell, RefCell},
    panic::{AssertUnwindSafe, catch_unwind},
    rc::{Rc, Weak},
};

#[derive(Default)]
struct Context {
    plans: OutputPlans,
    layouts: RefCell<Vec<Weak<DynamicLayout>>>,
    fail_at: Cell<usize>,
    panic: Cell<bool>,
    calls: Cell<usize>,
}
impl OutputContext for Context {
    fn register<T: NativeOutput>(&self) -> Result<(), String> {
        self.plans.register::<T>(self)
    }
    fn plan<T: NativeOutput>(&self) -> Result<OutputRef<T>, String> {
        self.plans.plan(self)
    }
    fn layout(&self, ty: &Type) -> Result<Rc<DynamicLayout>, String> {
        let call = self.calls.get() + 1;
        self.calls.set(call);
        if call == self.fail_at.get() {
            assert!(!self.panic.get(), "injected preparation panic");
            return Err("injected preparation failure".into());
        }
        let layout = DynamicLayout::of::<i32>(ty.clone());
        self.layouts.borrow_mut().push(Rc::downgrade(&layout));
        Ok(layout)
    }
    fn generator_plan(&self, _: Type, _: Type) -> Result<OutputPlan<NativeGenerator>, String> {
        unreachable!()
    }
}

// Two Rust types intentionally share a language output type. Their cached
// converters must still be distinct and must work from either recursive root.
enum A {
    End,
    Next(Box<B>),
}
struct B(Box<A>);
impl NativeOutput for A {
    fn output_type() -> Type {
        Type::I32
    }
    fn prepare(context: &impl OutputContext) -> Result<OutputPlan<Self>, String> {
        let child = context.plan::<B>()?;
        Ok(OutputPlan::new(
            context.layout(&Type::I32)?,
            move |value, layout| match value {
                A::End => DynamicValue::from_rust(layout, 42_i32),
                A::Next(value) => child.encode(*value),
            },
        ))
    }
}
impl NativeOutput for B {
    fn output_type() -> Type {
        Type::I32
    }
    fn prepare(context: &impl OutputContext) -> Result<OutputPlan<Self>, String> {
        let child = context.plan::<A>()?;
        Ok(OutputPlan::new(
            context.layout(&Type::I32)?,
            move |value: Self, _| child.encode(*value.0),
        ))
    }
}

#[test]
fn every_recursive_root_outlives_its_cache_and_releases_its_group() {
    let context = Context::default();
    let first = context.plan::<A>().unwrap();
    assert!(first.same_plan(&context.plan::<A>().unwrap()));
    let second = context.plan::<B>().unwrap();
    let layouts = context.layouts.borrow().clone();
    drop(context);
    drop(first);
    let input = B(Box::new(A::Next(Box::new(B(Box::new(A::End))))));
    assert_eq!(
        second.encode(input).unwrap().into_rust::<i32>().ok(),
        Some(42)
    );
    assert!(layouts.iter().all(|layout| layout.upgrade().is_some()));
    drop(second);
    assert!(layouts.iter().all(|layout| layout.upgrade().is_none()));
}

#[test]
fn errors_and_panics_rollback_completed_children_and_allow_retry() {
    for panic in [false, true] {
        let context = Context::default();
        let existing = context.plan::<i32>().unwrap();
        context.fail_at.set(context.calls.get() + 2);
        context.panic.set(panic);
        let result = catch_unwind(AssertUnwindSafe(|| context.plan::<A>()));
        if panic {
            assert!(result.is_err());
        } else {
            assert!(
                result
                    .unwrap()
                    .err()
                    .unwrap()
                    .contains("injected preparation failure")
            );
        }
        let layouts = context.layouts.borrow().clone();
        assert!(layouts[1..].iter().all(|layout| layout.upgrade().is_none()));
        assert!(existing.same_plan(&context.plan::<i32>().unwrap()));
        context.fail_at.set(0);
        let output = context
            .plan::<B>()
            .unwrap()
            .encode(B(Box::new(A::End)))
            .unwrap();
        assert_eq!(output.into_rust::<i32>().ok(), Some(42));
        assert!(
            context.calls.get() >= 5,
            "both cyclic entries must be rebuilt"
        );
    }
}

#[test]
fn preparation_cannot_retain_its_own_group() {
    struct Invalid;
    impl NativeOutput for Invalid {
        fn output_type() -> Type {
            Type::I32
        }
        fn prepare(context: &impl OutputContext) -> Result<OutputPlan<Self>, String> {
            let dependency = context.plan::<Self>()?.retain()?;
            Ok(OutputPlan::new(
                context.layout(&Type::I32)?,
                move |value, _| dependency.encode(value),
            ))
        }
    }
    let context = Context::default();
    for _ in 0..2 {
        assert!(
            context
                .plan::<Invalid>()
                .err()
                .unwrap()
                .contains("during preparation")
        );
    }
    assert!(context.plan::<i32>().is_ok());
}
