use rils_bytecode::{BytecodeModule, compile};
use rils_runtime::eval_value;

#[test]
fn exclusive_mut_borrow_nll_reborrow_and_disjoint_fields_agree_across_backends() {
    let source = include_str!("fixtures/exclusive_mut_borrow/valid_nll_and_reborrow.rils");
    let interpreted = eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
    let bytes = compiled.to_bytes().unwrap();
    let loaded = BytecodeModule::from_bytes(&bytes).unwrap();
    for (backend, value) in [
        ("interpreter", interpreted),
        ("VM", compiled.execute_value().unwrap()),
        ("loaded VM", loaded.execute_value().unwrap()),
    ] {
        assert_eq!(value.get_cloned::<i32>(), Ok(98), "{backend}");
    }
}

#[test]
fn exclusive_mut_borrow_conflicts_are_rejected_consistently() {
    let cases = [
        (
            "simultaneous &mut",
            "fn f() { let mut x = 1; let a = &mut x; let b = &mut x; *a = 2; *b = 3; } f()",
            "more than once at a time",
        ),
        (
            "shared then &mut",
            "fn f() { let mut x = 1; let a = &x; let b = &mut x; *b = 2; let _ = *a; } f()",
            "also borrowed as immutable",
        ),
        (
            "&mut then shared",
            "fn f() { let mut x = 1; let a = &mut x; let b = &x; *a = 2; let _ = *b; } f()",
            "also borrowed as mutable",
        ),
        (
            "read while mutably borrowed",
            "fn f() { let mut x = 1; let a = &mut x; let y = x; *a = y; } f()",
            "mutably borrowed",
        ),
        (
            "write while shared borrowed",
            "fn f() { let mut x = 1; let a = &x; x = 2; let _ = *a; } f()",
            "cannot assign to `x` because it is borrowed",
        ),
        (
            "move while borrowed",
            "fn f() { let mut s = \"hi\".to_string(); let a = &mut s; let m = s; *a = \"bye\".to_string(); } f()",
            "while it is referenced",
        ),
        (
            "reborrow freeze violation",
            "fn f() { let mut x = 1; let r1 = &mut x; let r2 = &mut *r1; *r1 = 2; *r2 = 3; } f()",
            "borrowed",
        ),
        (
            "intra-call aliasing &mut arguments",
            "fn two(a: &mut i32, b: &mut i32) { *a = 1; *b = 2; } fn f() { let mut x = 0; two(&mut x, &mut x); } f()",
            "more than once at a time",
        ),
        (
            "intra-call aliasing reborrowed arguments",
            "fn two(a: &mut i32, b: &mut i32) { *a = 1; *b = 2; } fn f() { let mut x = 0; let r = &mut x; two(r, r); } f()",
            "more than once at a time",
        ),
        (
            "&mut move without type annotation",
            "fn f() { let mut x = 1; let r1 = &mut x; let r2 = r1; *r1 = 2; *r2 = 3; } f()",
            "use of moved value `r1`",
        ),
        (
            "conservative distinct array index overlap",
            "fn f() { let mut a = [1, 2]; let x = &mut a[0usize]; let y = &mut a[1usize]; *x = 3; *y = 4; } f()",
            "more than once at a time",
        ),
        (
            "&mut T does not implement Copy",
            "fn dup<T: Copy>(v: T) -> (T, T) { (v, v) } fn f() { let mut x = 1; dup(&mut x); } f()",
            "Copy",
        ),
        (
            "&mut T does not implement Clone",
            "fn dup<T: Clone>(v: T) -> T { v.clone() } fn f() { let mut x = 1; dup(&mut x); } f()",
            "Clone",
        ),
    ];

    for (name, source, expected) in cases {
        let compile_err = compile(source)
            .err()
            .unwrap_or_else(|| panic!("compiler accepted {name}:\n{source}"))
            .to_string();
        assert!(
            compile_err.contains(expected),
            "{name} (compile): expected `{expected}`, got `{compile_err}`"
        );
        let interp_err = eval_value(source)
            .expect_err(&format!("interpreter accepted {name}:\n{source}"))
            .to_string();
        assert!(
            interp_err.contains(expected),
            "{name} (interpreter): expected `{expected}`, got `{interp_err}`"
        );
    }
}
