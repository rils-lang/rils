use rils_bytecode::{BytecodeModule, compile};

#[test]
fn type_and_impl_callable_bounds_match_across_interpreter_and_vm() {
    let source = include_str!("fixtures/type_impl_callable_bounds.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for value in [
        interpreted,
        compiled.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true));
    }
}

#[test]
fn type_and_impl_callable_bounds_reject_invalid_capabilities_and_signatures() {
    let cases = [
        (
            "wrong signature on struct",
            r#"
            struct Runner<F: Fn<(i32,), i32>> { func: F }
            fn take_bool(x: bool) -> i32 { if x { 1 } else { 0 } }
            let _ = Runner { func: take_bool };
            "#,
        ),
        (
            "FnOnce passed to Fn struct",
            r#"
            struct Runner<F: Fn<(i32,), i32>> { func: F }
            fn make_once(text: string) -> fn(i32) -> i32 {
                fn consume(x: i32) -> i32 { let moved = text; x + moved.len() as i32 }
                consume
            }
            let _ = Runner { func: make_once("hi".to_string()) };
            "#,
        ),
        (
            "FnMut passed to Fn struct",
            r#"
            struct State { n: i32 }
            struct Runner<F: Fn<(i32,), i32>> { func: F }
            fn make_mut() -> fn(i32) -> i32 {
                let mut state = State { n: 0 };
                fn step(x: i32) -> i32 { state.n = state.n + x; state.n }
                step
            }
            let _ = Runner { func: make_mut() };
            "#,
        ),
        (
            "FnOnce passed to FnMut struct",
            r#"
            struct Mapper<T, U, F: FnMut<(T,), U>> { transform: F }
            fn make_once(text: string) -> fn(i32) -> i32 {
                fn consume(x: i32) -> i32 { let moved = text; x + moved.len() as i32 }
                consume
            }
            let _ = Mapper { transform: make_once("hi".to_string()) };
            "#,
        ),
        (
            "FnOnce passed to Fn enum tuple variant",
            r#"
            enum SharedAction<F: Fn<(), string>> { Pending(F), Idle }
            fn make_once(text: string) -> fn() -> string {
                fn consume() -> string { text }
                consume
            }
            let _ = SharedAction::Pending(make_once("hi".to_string()));
            "#,
        ),
        (
            "FnOnce passed to Fn enum record variant",
            r#"
            enum NamedAction<F: Fn<(), string>> { Apply { func: F }, Idle }
            fn make_once(text: string) -> fn() -> string {
                fn consume() -> string { text }
                consume
            }
            let _ = NamedAction::Apply { func: make_once("hi".to_string()) };
            "#,
        ),
        (
            "FnOnce passed to Fn type alias annotation",
            r#"
            struct BoxedFn<F> { func: F }
            type SharedBox<F: Fn<(), string>> = BoxedFn<F>;
            fn make_once(text: string) -> fn() -> string {
                fn consume() -> string { text }
                consume
            }
            let _: SharedBox<fn() -> string> = BoxedFn { func: make_once("hi".to_string()) };
            "#,
        ),
        (
            "FnOnce passed to concrete Fn type alias annotation",
            r#"
            struct BoxedFn<F> { func: F }
            type SharedBox<F: Fn<(), string>> = BoxedFn<F>;
            type ConcreteSharedBox = SharedBox<fn() -> string>;
            fn make_once(text: string) -> fn() -> string {
                fn consume() -> string { text }
                consume
            }
            let _: ConcreteSharedBox = BoxedFn { func: make_once("hi".to_string()) };
            "#,
        ),
        (
            "FnOnce in unconstrained struct calling Fn impl method",
            r#"
            struct BoxedFn<F> { func: F }
            impl<F: Fn<(i32,), i32>> BoxedFn<F> {
                fn twice(&self, x: i32) -> i32 { (self.func)(x) + (self.func)(x) }
            }
            fn make_once(text: string) -> fn(i32) -> i32 {
                fn consume(x: i32) -> i32 { let moved = text; x + moved.len() as i32 }
                consume
            }
            let boxed = BoxedFn { func: make_once("hi".to_string()) };
            boxed.twice(1)
            "#,
        ),
        (
            "FnMut in unconstrained struct calling Fn trait impl",
            r#"
            trait Runnable { fn invoke(&self, x: i32) -> i32; }
            struct State { n: i32 }
            struct BoxedFn<F> { func: F }
            impl<F: Fn<(i32,), i32>> Runnable for BoxedFn<F> {
                fn invoke(&self, x: i32) -> i32 { (self.func)(x) }
            }
            fn make_mut() -> fn(i32) -> i32 {
                let mut state = State { n: 0 };
                fn step(x: i32) -> i32 { state.n = state.n + x; state.n }
                step
            }
            let boxed = BoxedFn { func: make_mut() };
            boxed.invoke(1)
            "#,
        ),
        (
            "calling FnOnce field twice in impl body",
            r#"
            struct BoxedFn<F> { func: F }
            impl<F: FnOnce<(), string>> BoxedFn<F> {
                fn bad(self) -> string {
                    let _ = (self.func)();
                    (self.func)()
                }
            }
            fn make_once(text: string) -> fn() -> string {
                fn consume() -> string { text }
                consume
            }
            let b = BoxedFn { func: make_once("hi".to_string()) };
            b.bad()
            "#,
        ),
        (
            "calling FnOnce field through shared self in impl body",
            r#"
            struct BoxedFn<F> { func: F }
            impl<F: FnOnce<(), string>> BoxedFn<F> {
                fn bad(&self) -> string { (self.func)() }
            }
            fn make_once(text: string) -> fn() -> string {
                fn consume() -> string { text }
                consume
            }
            let b = BoxedFn { func: make_once("hi".to_string()) };
            b.bad()
            "#,
        ),
        (
            "erased fn parameter passed to Fn struct",
            r#"
            struct Runner<F: Fn<(i32,), i32>> { func: F }
            fn wrap(f: fn(i32) -> i32) -> Runner<fn(i32) -> i32> {
                Runner { func: f }
            }
            fn double(x: i32) -> i32 { x * 2 }
            wrap(double)
            "#,
        ),
        (
            "non-callable type calling Fn impl method",
            r#"
            struct BoxedFn<F> { func: F }
            impl<F: Fn<(i32,), i32>> BoxedFn<F> {
                fn twice(&self, x: i32) -> i32 { (self.func)(x) + (self.func)(x) }
            }
            let b = BoxedFn { func: 42i32 };
            b.twice(1)
            "#,
        ),
        (
            "FnOnce pattern binding called twice from enum parameter",
            r#"
            enum Action<F: FnOnce<(), string>> { Pending(F), Done(string) }
            fn bad(a: Action<fn() -> string>) -> string {
                match a {
                    Action::Pending(f) => {
                        let _ = f();
                        f()
                    }
                    Action::Done(s) => s,
                }
            }
            fn make_once(text: string) -> fn() -> string {
                fn consume() -> string { text }
                consume
            }
            bad(Action::Pending(make_once("hi".to_string())))
            "#,
        ),
    ];

    for (label, source) in cases {
        assert!(
            rils_runtime::eval_value(source).is_err(),
            "interpreter should reject `{label}`:\n{source}"
        );
        assert!(
            compile(source).is_err(),
            "compiler should reject `{label}`:\n{source}"
        );
    }
}
