use rils::{BytecodeModule, analysis::analyze, compile, eval_value};

fn assert_true_across_backends(name: &str, source: &str) {
    let analyzed =
        analyze(source).unwrap_or_else(|error| panic!("analyzer failed to parse {name}: {error}"));
    assert!(
        analyzed.diagnostics.is_empty(),
        "analyzer rejected {name}: {:?}",
        analyzed.diagnostics
    );

    let interpreted =
        eval_value(source).unwrap_or_else(|error| panic!("interpreter rejected {name}: {error}"));
    let compiled =
        compile(source).unwrap_or_else(|error| panic!("compiler rejected {name}: {error}"));
    let bytes = compiled
        .to_bytes()
        .unwrap_or_else(|error| panic!("serialization failed for {name}: {error}"));
    let loaded = BytecodeModule::from_bytes(&bytes)
        .unwrap_or_else(|error| panic!("deserialization failed for {name}: {error}"));
    let vm_value = compiled
        .execute_value()
        .unwrap_or_else(|error| panic!("VM rejected {name}: {error}"));
    let loaded_value = loaded
        .execute_value()
        .unwrap_or_else(|error| panic!("loaded VM rejected {name}: {error}"));

    for (backend, value) in [
        ("interpreter", interpreted),
        ("vm", vm_value),
        ("loaded", loaded_value),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true), "{name} ({backend})");
    }
}

fn assert_rejected_everywhere(name: &str, source: &str, expected_substring: Option<&str>) {
    let analyzed_messages: Vec<String> = match analyze(source) {
        Ok(doc) => doc.diagnostics.into_iter().map(|d| d.message).collect(),
        Err(err) => vec![err.to_string()],
    };
    assert!(
        !analyzed_messages.is_empty(),
        "analyzer unexpectedly accepted {name}"
    );
    let compile_err = compile(source)
        .err()
        .unwrap_or_else(|| panic!("compiler unexpectedly accepted {name}"));
    let eval_err = eval_value(source)
        .err()
        .unwrap_or_else(|| panic!("interpreter unexpectedly accepted {name}"));
    if let Some(needle) = expected_substring {
        let diag_matches = analyzed_messages
            .iter()
            .any(|message| message.contains(needle));
        assert!(
            diag_matches,
            "analyzer diagnostic for {name} did not contain `{needle}`: {analyzed_messages:?}"
        );
        assert!(
            compile_err.to_string().contains(needle),
            "compiler error for {name} did not contain `{needle}`: {compile_err}"
        );
        assert!(
            eval_err.to_string().contains(needle),
            "interpreter error for {name} did not contain `{needle}`: {eval_err}"
        );
    }
}

#[test]
fn closure_expression_forms_and_contextual_inference() {
    assert_true_across_backends(
        "basic closure forms",
        r#"
        fn test() -> bool {
            let zero = || 42;
            let add: fn(i32, i32) -> i32 = |a, b,| a + b;
            let explicit = |x: i32| -> i32 {
                let y = x * 2;
                y + 1
            };
            let mut_param: fn(i32) -> i32 = |mut x| {
                x = x + 5;
                x
            };
            let immediate = (|x: i32| x * 3)(7);
            let nested = |x: i32| move |y: i32| x + y;
            let add10 = nested(10);

            zero() == 42
                && add(3, 4) == 7
                && explicit(5) == 11
                && mut_param(6) == 11
                && immediate == 21
                && add10(32) == 42
        }
        test()
        "#,
    );

    assert_true_across_backends(
        "iterator and collection callbacks with contextual inference",
        r#"
        fn to_args(items: &[&str]) -> Vec<string> {
            items.iter().map(|item| item.to_string()).collect()
        }

        fn test() -> bool {
            let args = to_args(&["--env", "prod", "app"]);
            assert!(args.len() == 3);
            assert!(args[0] == "--env" && args[1] == "prod" && args[2] == "app");

            let nums = vec![1, 2, 3, 4, 5, 6];
            let evens: Vec<i32> = nums.iter().filter(|x| **x % 2 == 0).map(|x| *x * 10).collect();
            let sum = nums.iter().fold(0, |acc, x| acc + *x);
            let found = nums.iter().find(|x| **x > 4).map(|x| *x);

            let mut sorted = vec![3, 1, 4, 2];
            sorted.sort_by(|a, b| b.cmp(a));
            sorted.retain(|x| *x >= 2);

            let opt = Some(21).map(|x| x * 2);
            let res: Result<i32, i32> = Err(5);
            let mapped_err = res.map_err(|e| e + 1);
            let twice = core::ops::apply_twice(3, |x| x * 2);
            let combined = core::ops::combine(10, 20, |a, b| a + b);

            evens == vec![20, 40, 60]
                && sum == 21
                && found == Some(5)
                && sorted == vec![4, 3, 2]
                && opt == Some(42)
                && mapped_err == Err(6)
                && twice == 12
                && combined == 30
        }
        test()
        "#,
    );

    assert_true_across_backends(
        "generic higher-order functions and try operator inside closures",
        r#"
        fn apply<T, U, F: Fn<(T,), U>>(value: T, f: F) -> U {
            f(value)
        }

        fn half_even(n: i32) -> Option<i32> {
            if n % 2 == 0 {
                Some(n / 2)
            } else {
                None
            }
        }

        fn test() -> bool {
            let doubled = apply(21, |x| x * 2);
            let f: fn(i32) -> Option<i32> = |n| Some(half_even(n)? + 1);
            doubled == 42 && f(10) == Some(6) && f(9) == None
        }
        test()
        "#,
    );
}

#[test]
fn closure_captures_capabilities_and_move_semantics() {
    assert_true_across_backends(
        "shared Fn, mutable FnMut, and consuming FnOnce captures",
        r#"
        fn call_fn<F: Fn<(i32,), i32>>(f: F, x: i32) -> i32 {
            f(x) + f(x)
        }

        fn call_mut<F: FnMut<(i32,), i32>>(f: F, a: i32, b: i32) -> i32 {
            f(a) + f(b)
        }

        fn call_once<F: FnOnce<(), usize>>(f: F) -> usize {
            f()
        }

        fn consume(v: Vec<i32>) -> usize {
            v.len()
        }

        fn test() -> bool {
            let factor = 3;
            let shared = |x: i32| x * factor;
            let shared_res = call_fn(shared, 4);

            let mut acc = 10;
            let add_to_acc = |delta: i32| {
                acc = acc + delta;
                acc
            };
            let mut_res = call_mut(add_to_acc, 5, 7);

            let payload = vec![1, 2, 3, 4];
            let once = || consume(payload);
            let once_res = call_once(once);

            shared_res == 24 && mut_res == 37 && acc == 22 && once_res == 4
        }
        test()
        "#,
    );

    assert_true_across_backends(
        "move closures own non-Copy values, snapshot Copy values, and isolate loop captures",
        r#"
        fn make_prefixer(prefix: string) -> fn(&str) -> string {
            move |name: &str| format!("{}:{}", prefix, name)
        }

        fn make_counter(mut start: i32) -> fn() -> i32 {
            move || {
                start = start + 1;
                start
            }
        }

        fn test() -> bool {
            let prefixer = make_prefixer("rils".to_string());
            let labeled = prefixer("closure");

            let mut base = 10;
            let snapshot = move || base;
            base = 99;

            let counter = make_counter(0);
            let c1 = counter();
            let c2 = counter();

            let mut getters: Vec<fn() -> i32> = Vec::new();
            for i in 0..4 {
                getters.push(move || i * 10);
            }
            let sum = getters[0]() + getters[1]() + getters[2]() + getters[3]();

            // Static &str literal capture is allowed, and unrelated local references do not block closures.
            let tag = "ok";
            let local_val = 7;
            let _unused_ref = &local_val;
            let read_tag = || tag;

            labeled == "rils:closure"
                && snapshot() == 10
                && base == 99
                && c1 == 1
                && c2 == 2
                && sum == 60
                && read_tag() == "ok"
        }
        test()
        "#,
    );
}

#[test]
fn closure_error_paths_are_rejected_consistently() {
    assert_rejected_everywhere(
        "standalone unannotated closure parameter with no type context",
        r#"
        let f = |x| x;
        f
        "#,
        Some("cannot infer"),
    );

    assert_rejected_everywhere(
        "capturing local reference in closure",
        r#"
        fn test() -> i32 {
            let x = 1;
            let r = &x;
            let f = || *r;
            f()
        }
        test()
        "#,
        Some("reference"),
    );

    assert_rejected_everywhere(
        "capturing local &str slice in closure",
        r#"
        fn test() -> usize {
            let s = "hello".to_string();
            let slice: &str = &s;
            let f = || slice.len();
            f()
        }
        test()
        "#,
        Some("reference"),
    );

    assert_rejected_everywhere(
        "use after move into move closure",
        r#"
        fn test() -> usize {
            let s = "hello".to_string();
            let f = move || s.len();
            let a = s.len();
            a + f()
        }
        test()
        "#,
        Some("moved"),
    );

    assert_rejected_everywhere(
        "move closure capturing mutably borrowed local",
        r#"
        fn test() -> i32 {
            let mut x = 1;
            let r = &mut x;
            let f = move || x;
            *r = 2;
            f()
        }
        test()
        "#,
        None,
    );

    assert_rejected_everywhere(
        "break inside closure inside loop",
        r#"
        fn test() {
            loop {
                let f = || {
                    break;
                };
                f();
                break;
            }
        }
        test()
        "#,
        Some("break"),
    );

    assert_rejected_everywhere(
        "calling FnOnce closure where Fn is required",
        r#"
        fn call_fn<F: Fn<(), usize>>(f: F) -> usize {
            f() + f()
        }
        fn consume(v: Vec<i32>) -> usize {
            v.len()
        }
        fn test() -> usize {
            let v = vec![1, 2, 3];
            call_fn(|| consume(v))
        }
        test()
        "#,
        None,
    );
}
