use rils_bytecode::{BytecodeHost, BytecodeModule, compile};

fn assert_all_backends_true(source: &str) {
    let mut engine = rils_runtime::Engine::new();
    let interp = engine.eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    let vm = compiled.execute_value().unwrap();
    let reloaded = loaded.execute_value().unwrap();
    for (name, val) in [("interp", interp), ("vm", vm), ("reloaded", reloaded)] {
        assert_eq!(val.get_cloned::<bool>(), Ok(true), "backend={name}");
    }
}

#[test]
fn record_literal_shorthand_and_control_flow_disambiguation_agree_across_backends() {
    let source = r#"
struct Point {
    x: i32,
    y: i32,
}

struct Wrap {
    v: i32,
}

enum Event {
    Move { x: i32, y: i32 },
}

fn make_point(x: i32, y: i32) -> Point {
    Point { x, y }
}

fn check_point(p: Point) -> bool {
    p.x + p.y == 30
}

fn run() -> bool {
    let x = 10;
    let y = 20;
    let p1 = make_point(x, y);
    let p2 = Point { x, y: 20 };
    let p3 = Point { x: 10, y };
    let v = 7;
    let w = Wrap { v };
    let ev = Event::Move { x, y };

    assert!(p1.x == 10 && p1.y == 20);
    assert!(p2.x == 10 && p2.y == 20);
    assert!(p3.x == 10 && p3.y == 20);
    assert!(w.v == 7);

    let ev_sum = match ev {
        Event::Move { x, y } => x + y,
    };
    assert!(ev_sum == 30);

    // Control-flow headers must NOT treat `{ x }` as a record literal,
    // while parenthesized or call-argument shorthand record literals still work.
    let flag = true;
    let picked = if flag { x } else { y };
    assert!(picked == 10);
    assert!(if check_point(Point { x, y }) { true } else { false });
    assert!(if (Point { x, y }).x == 10 { true } else { false });

    let mut count = 0;
    let mut keep = true;
    while keep {
        count = count + 1;
        keep = false;
    }
    assert!(count == 1);

    true
}

run()
"#;
    assert_all_backends_true(source);
}

#[test]
fn unsuffixed_integer_literal_inference_works_in_loops_and_comparisons() {
    let source = r#"
fn run() -> bool {
    let items = vec![10, 20, 30, 40];

    // Forward constraint from `items.len()` propagates to `i = 0` and `i = i + 1`.
    let mut sum = 0;
    let mut i = 0;
    while i < items.len() {
        sum = sum + items[i];
        i = i + 1;
    }
    assert!(sum == 100);

    // Delayed constraint: `i < 3` is seen BEFORE `items[i]` fixes `i` to `usize`.
    let mut partial = 0;
    let mut j = 0;
    while j < 3 {
        partial = partial + items[j];
        j = j + 1;
    }
    assert!(partial == 60);

    // Arithmetic on unfixed integer literals followed by indexing.
    let base = 1;
    let next = base + 2;
    assert!(items[next] == 40);
    assert!(items[base + 1] == 30);

    // Equality between two unfixed vars then constrained by indexing.
    let a = 1;
    let b = 1;
    let mut eq_val = 0;
    if a == b {
        eq_val = items[a];
    }
    assert!(eq_val == 20);

    // Unfixed literal compared with narrow unsigned type.
    let byte_val = 5;
    assert!(byte_val == 5u8);

    true
}

run()
"#;
    assert_all_backends_true(source);
}

#[test]
fn borrowed_collection_into_iterator_works_across_all_collections_and_enforces_borrows() {
    let source = r#"
use std::collections::{BinaryHeap, BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

fn run() -> bool {
    // &Vec and &mut Vec
    let mut v = vec![1, 2, 3];
    for x in &mut v {
        *x = *x + 10;
    }
    let mut v_sum = 0;
    for x in &v {
        v_sum = v_sum + *x;
    }
    v.push(99); // borrow released after loop
    assert!(v_sum == 36 && v.len() == 4);

    // &[T; N] and &mut [T; N]
    let mut arr = [2, 4, 6];
    for x in &mut arr {
        *x = *x * 2;
    }
    let mut arr_sum = 0;
    for x in &arr {
        arr_sum = arr_sum + *x;
    }
    assert!(arr_sum == 24);

    // &HashMap and &mut HashMap
    let mut hm: HashMap<string, i32> = HashMap::new();
    hm.insert("a".to_string(), 1);
    hm.insert("b".to_string(), 2);
    for (_, val) in &mut hm {
        *val = *val + 10;
    }
    let mut hm_sum = 0;
    for (_, val) in &hm {
        hm_sum = hm_sum + *val;
    }
    assert!(hm_sum == 23);

    // &HashSet
    let mut hs: HashSet<i32> = HashSet::new();
    hs.insert(5);
    hs.insert(7);
    let mut hs_sum = 0;
    for x in &hs {
        hs_sum = hs_sum + *x;
    }
    assert!(hs_sum == 12);

    // &BTreeMap and &mut BTreeMap
    let mut bm: BTreeMap<i32, i32> = BTreeMap::new();
    bm.insert(1, 10);
    bm.insert(2, 20);
    for (_, val) in &mut bm {
        *val = *val + 1;
    }
    let mut bm_sum = 0;
    for (k, val) in &bm {
        bm_sum = bm_sum + *k + *val;
    }
    assert!(bm_sum == 35);

    // &BTreeSet
    let mut bs: BTreeSet<i32> = BTreeSet::new();
    bs.insert(3);
    bs.insert(9);
    let mut bs_sum = 0;
    for x in &bs {
        bs_sum = bs_sum + *x;
    }
    assert!(bs_sum == 12);

    // &VecDeque and &mut VecDeque
    let mut dq: VecDeque<i32> = VecDeque::new();
    dq.push_back(4);
    dq.push_back(6);
    for x in &mut dq {
        *x = *x + 5;
    }
    let mut dq_sum = 0;
    for x in &dq {
        dq_sum = dq_sum + *x;
    }
    assert!(dq_sum == 20);

    // &BinaryHeap
    let mut bh: BinaryHeap<i32> = BinaryHeap::new();
    bh.push(3);
    bh.push(8);
    let mut bh_sum = 0;
    for x in &bh {
        bh_sum = bh_sum + *x;
    }
    assert!(bh_sum == 11);

    true
}

run()
"#;
    assert_all_backends_true(source);

    // Mutating a collection while iterating `&col` must be rejected by borrow checker.
    let bad_borrow = r#"
fn bad() {
    let mut v = vec![1, 2, 3];
    for x in &v {
        v.push(*x);
    }
}
bad()
"#;
    let analysis = rils_frontend::analysis::analyze(bad_borrow).unwrap();
    assert!(
        !analysis.diagnostics.is_empty(),
        "mutating `v` during `for x in &v` must produce a borrow diagnostic"
    );
}

#[test]
fn try_operator_converts_errors_via_from_across_backends_and_rejects_missing_from() {
    let source = r#"
struct LowError {
    code: i32,
}

enum AppError {
    Low(i32),
    Msg(string),
}

impl core::convert::From<LowError> for AppError {
    fn from(err: LowError) -> AppError {
        AppError::Low(err.code)
    }
}

impl core::convert::From<string> for AppError {
    fn from(msg: string) -> AppError {
        AppError::Msg(msg)
    }
}

fn fail_low() -> Result<i32, LowError> {
    Err(LowError { code: 404 })
}

fn ok_low() -> Result<i32, LowError> {
    Ok(21)
}

fn fail_str() -> Result<i32, &str> {
    Err("bad input")
}

fn propagate_user_from(should_fail: bool) -> Result<i32, AppError> {
    let a = if should_fail { fail_low()? } else { ok_low()? };
    Ok(a * 2)
}

fn propagate_str_to_string() -> Result<i32, string> {
    let n = fail_str()?;
    Ok(n)
}

fn propagate_numeric_from() -> Result<i32, i32> {
    let res: Result<i32, u8> = Err(7u8);
    let v = res?;
    Ok(v)
}

fn run() -> bool {
    assert!(match propagate_user_from(false) {
        Ok(v) => v == 42,
        Err(_) => false,
    });
    assert!(match propagate_user_from(true) {
        Err(AppError::Low(code)) => code == 404,
        _ => false,
    });
    assert!(match propagate_str_to_string() {
        Err(msg) => msg == "bad input",
        _ => false,
    });
    assert!(match propagate_numeric_from() {
        Err(code) => code == 7,
        _ => false,
    });
    true
}

run()
"#;
    assert_all_backends_true(source);

    // Test stdlib `From<std::io::Error> for string` and `From<std::env::VarError> for string` via `?`.
    let std_from_source = r#"
fn try_read_missing() -> Result<string, string> {
    let text = std::fs::read_to_string("__rils_definitely_missing_file_for_try_from_test__.txt")?;
    Ok(text)
}

fn try_missing_env() -> Result<string, string> {
    let val = std::env::var("__RILS_DEFINITELY_MISSING_ENV_FOR_TRY_FROM_TEST__")?;
    Ok(val)
}

fn run() -> bool {
    let io_ok = match try_read_missing() {
        Err(msg) => msg.contains("__rils_definitely_missing_file_for_try_from_test__.txt"),
        Ok(_) => false,
    };
    let env_ok = match try_missing_env() {
        Err(msg) => msg == "environment variable not present",
        Ok(_) => false,
    };
    io_ok && env_ok
}

run()
"#;
    let mut engine = rils_runtime::Engine::new();
    let interp = engine.eval_value(std_from_source).unwrap();
    let compiled = compile(std_from_source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    let mut host = BytecodeHost::standard();
    host.enable_standard_fs().unwrap();
    host.enable_standard_env().unwrap();
    let vm = compiled.execute_value_with_host(&host).unwrap();
    let reloaded = loaded.execute_value_with_host(&host).unwrap();
    for (name, val) in [("interp", interp), ("vm", vm), ("reloaded", reloaded)] {
        assert_eq!(
            val.get_cloned::<bool>(),
            Ok(true),
            "std From backend={name}"
        );
    }

    // Incompatible error types without `From` must fail static type checking.
    let bad_try = r#"
struct ErrA {}
struct ErrB {}

fn inner() -> Result<i32, ErrA> {
    Ok(1)
}

fn outer() -> Result<i32, ErrB> {
    let x = inner()?;
    Ok(x)
}
"#;
    let analysis = rils_frontend::analysis::analyze(bad_try).unwrap();
    assert!(
        analysis
            .diagnostics
            .iter()
            .any(|d| d.message.contains("does not implement `From<")),
        "expected missing From diagnostic, got: {:?}",
        analysis.diagnostics
    );
}
