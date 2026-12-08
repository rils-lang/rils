use rils_frontend::analysis::analyze;

fn diagnostics(source: &str) -> Vec<String> {
    analyze(source)
        .unwrap()
        .diagnostics
        .into_iter()
        .map(|d| d.message)
        .collect()
}

#[test]
fn accepts_valid_conversion_collection_and_constrained_bounds() {
    let source = r#"
        struct Meters { value: i64 }
        impl From<i32> for Meters {
            fn from(value: i32) -> Meters { Meters { value: i64::from(value) } }
        }
        fn collect_all<T, I: Iterator<Item = T>, B: FromIterator<T>>(iter: I) -> B {
            iter.collect()
        }
        fn convert<T: Into<Meters>>(value: T) -> Meters {
            value.into()
        }
        fn try_narrow(x: i64) -> Result<i16, TryFromIntError> {
            let y: i16 = x.try_into()?;
            Ok(y)
        }
        fn run() {
            let m = convert(12i32);
            let a: i64 = 7i32.into();
            let b: f64 = 1.5f32.into();
            let c = (0..4).collect::<Vec<i32>>();
            let c64 = (0i64..4i64).collect::<Vec<i64>>();
            let mut s = string::from("hi");
            s.extend(['!', '?']);
            let v: Vec<i32> = collect_all(0..3);
            let v64: Vec<i64> = collect_all(0i64..3i64);
            let _ = (m, a, b, c, c64, s, v, v64, try_narrow(5i64));
        }
    "#;
    let errors = diagnostics(source);
    assert!(errors.is_empty(), "unexpected diagnostics: {errors:?}");
}

#[test]
fn rejects_overlapping_blanket_convert_implementations() {
    let cases = [
        (
            "reflexive From",
            "struct Local { v: i32 } impl From<Local> for Local { fn from(x: Local) -> Local { x } }",
        ),
        (
            "blanket From for local",
            "struct Local { v: i32 } impl<T> From<T> for Local { fn from(x: T) -> Local { Local { v: 0 } } }",
        ),
        (
            "reflexive Into",
            "struct Local { v: i32 } impl Into<Local> for Local { fn into(self) -> Local { self } }",
        ),
        (
            "blanket Into with From",
            "struct Local { v: i32 } impl From<i32> for Local { fn from(v: i32) -> Local { Local { v: v } } } impl Into<Local> for i32 { fn into(self) -> Local { Local { v: self } } }",
        ),
        (
            "blanket TryInto with TryFrom",
            "struct Local { v: i32 } impl TryFrom<i32> for Local { type Error = string; fn try_from(v: i32) -> Result<Local, string> { Ok(Local { v: v }) } } impl TryInto<Local> for i32 { type Error = string; fn try_into(self) -> Result<Local, string> { Ok(Local { v: self }) } }",
        ),
    ];
    for (label, source) in cases {
        let errors = diagnostics(source);
        assert!(
            !errors.is_empty(),
            "{label}: expected coherence/overlap diagnostic"
        );
    }
}

#[test]
fn rejects_unconstrained_conversion_and_collect_calls() {
    let cases = [
        ("unconstrained into", "fn run() { let x = 1i32.into(); }"),
        (
            "unconstrained try_into",
            "fn run() { let x = 1i64.try_into(); }",
        ),
        (
            "unconstrained collect",
            "fn run() { let x = (0..3).collect(); }",
        ),
        (
            "unconstrained From::from",
            "fn run() { let x = From::from(1i32); }",
        ),
        (
            "unconstrained TryFrom::try_from",
            "fn run() { let x = TryFrom::try_from(1i64); }",
        ),
        (
            "unconstrained FromIterator::from_iter",
            "fn run() { let x = FromIterator::from_iter([1, 2]); }",
        ),
    ];
    for (label, source) in cases {
        let errors = diagnostics(source);
        assert!(
            !errors.is_empty(),
            "{label}: expected unconstrained inference error"
        );
    }
}

#[test]
fn rejects_invalid_numeric_conversions_mismatched_items_and_bad_turbofish() {
    let cases = [
        (
            "narrowing integer From",
            "fn run() { let x = i32::from(1i64); }",
        ),
        (
            "lossy int to f32 From",
            "fn run() { let x = f32::from(1i32); }",
        ),
        (
            "mismatched collect item type",
            "fn run() { let v: Vec<i32> = (0i64..3i64).collect(); }",
        ),
        (
            "non-FromIterator collect target",
            "fn run() { let v = (0..3).collect::<i32>(); }",
        ),
        (
            "turbofish arity mismatch",
            "fn run() { let v = (0..3).collect::<Vec<i64>, i64>(); }",
        ),
        (
            "mismatched ConstrainedTrait item",
            "fn take<I: IntoIterator<Item = i32>>(it: I) {} fn run() { take([1i64, 2i64]); }",
        ),
        (
            "mismatched extend item",
            "fn run() { let mut v: Vec<i32> = Vec::new(); v.extend([1i64, 2i64]); }",
        ),
    ];
    for (label, source) in cases {
        let errors = diagnostics(source);
        assert!(
            !errors.is_empty(),
            "{label}: expected type/trait diagnostic"
        );
    }
}

#[test]
fn enforces_ownership_moves_and_mutable_borrows_on_convert_and_extend() {
    let moved_after_into = r#"
        fn run() {
            let s = string::from("abc");
            let t: string = s.into();
            let _ = s.len();
            let _ = t;
        }
    "#;
    assert!(
        diagnostics(moved_after_into)
            .iter()
            .any(|msg| msg.contains("moved")),
        "expected move error after `.into()`: {:?}",
        diagnostics(moved_after_into)
    );

    let immutable_extend = r#"
        fn run() {
            let s = string::from("abc");
            s.extend(['d']);
        }
    "#;
    assert!(
        !diagnostics(immutable_extend).is_empty(),
        "expected mutability error for `string::extend` on immutable binding"
    );

    let shared_borrow_extend = r#"
        fn run() {
            let mut v = Vec::from([1, 2]);
            let r = &v;
            v.extend([3, 4]);
            let _ = r.len();
        }
    "#;
    assert!(
        !diagnostics(shared_borrow_extend).is_empty(),
        "expected aliasing borrow error for `Vec::extend` while shared ref is live"
    );
}
