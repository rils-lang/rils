use rils_bytecode::{BytecodeModule, compile};
use rils_runtime::Engine;

fn assert_backends(source: &str) {
    let compiled = compile(source).unwrap_or_else(|error| {
        panic!("bytecode compile failed for:\n{source}\nerror: {error}");
    });
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for (backend, value) in [
        (
            "interpreter",
            Engine::new().eval_value(source).map_err(|e| e.to_string()),
        ),
        ("vm", compiled.execute_value().map_err(|e| e.to_string())),
        (
            "deserialized vm",
            loaded.execute_value().map_err(|e| e.to_string()),
        ),
    ] {
        let value = value.unwrap_or_else(|error| {
            panic!("{backend} failed for:\n{source}\nerror: {error}");
        });
        assert_eq!(
            value.get_cloned::<bool>(),
            Ok(true),
            "{backend} returned unexpected value for:\n{source}"
        );
    }
}

fn assert_backends_reject(source: &str, expected: &str) {
    let interpreter_err = Engine::new()
        .eval_value(source)
        .expect_err(&format!("interpreter unexpectedly accepted:\n{source}"));
    let interpreter_msg = interpreter_err.to_string();
    assert!(
        interpreter_msg.contains(expected),
        "interpreter error `{interpreter_msg}` did not contain `{expected}` for:\n{source}"
    );

    let vm_msg = match compile(source) {
        Err(error) => error.to_string(),
        Ok(compiled) => {
            let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
            let err1 = compiled
                .execute_value()
                .expect_err(&format!("vm unexpectedly accepted:\n{source}"))
                .to_string();
            let err2 = loaded
                .execute_value()
                .expect_err(&format!("deserialized vm unexpectedly accepted:\n{source}"))
                .to_string();
            assert!(
                err2.contains(expected),
                "deserialized vm error `{err2}` did not contain `{expected}` for:\n{source}"
            );
            err1
        }
    };
    assert!(
        vm_msg.contains(expected),
        "bytecode/vm error `{vm_msg}` did not contain `{expected}` for:\n{source}"
    );
}

#[test]
fn temporary_builtin_and_iterator_receivers_auto_borrow_across_backends() {
    let source = r#"
use std::collections::{HashMap, HashSet};

fn make_vec() -> Vec<i32> {
    let mut values = Vec::new();
    values.push(10);
    values.push(20);
    values
}

fn make_map() -> HashMap<i32, i32> {
    let mut map = HashMap::new();
    map.insert(7, 70);
    map
}

fn make_set() -> HashSet<i32> {
    let mut set = HashSet::new();
    set.insert(9);
    set
}

fn make_string() -> string {
    string::from("rils")
}

let map = make_map();
let first_map = map.into_iter().next();
let map_ok = match first_map {
    Some(pair) => pair.0 == 7 && pair.1 == 70,
    None => false,
};

let vec_iter_ok = make_vec().into_iter().next() == Some(10);
let set_iter_ok = make_set().into_iter().next() == Some(9);
let len_ok = make_vec().len() == 2 && !make_vec().is_empty() && make_string().len() == 4;

// Temporary `&mut self` calls on collections & strings
make_vec().push(30);
let inserted = make_map().insert(7, 71);
make_string().push_str("!");

map_ok && vec_iter_ok && set_iter_ok && len_ok && inserted == Some(70)
"#;
    assert_backends(source);
}

#[test]
fn temporary_user_struct_trait_and_field_place_receivers_auto_borrow() {
    let source = r#"
struct Counter {
    value: i32,
}

impl Counter {
    fn new(value: i32) -> Counter {
        Counter { value: value }
    }

    fn get(&self) -> i32 {
        self.value
    }

    fn bump(&mut self, delta: i32) -> i32 {
        self.value = self.value + delta;
        self.value
    }
}

struct StepIter {
    current: i32,
    end: i32,
}

impl StepIter {
    fn new(start: i32, end: i32) -> StepIter {
        StepIter { current: start, end: end }
    }
}

impl Iterator for StepIter {
    type Item = i32;

    fn next(&mut self) -> Option<i32> {
        if self.current < self.end {
            let value = self.current;
            self.current = self.current + 1;
            Some(value)
        } else {
            None
        }
    }
}

struct Holder {
    iter: StepIter,
    counter: Counter,
}

let a = Counter::new(4).get();
let b = Counter::new(4).bump(6);
let c = StepIter::new(10, 12).next();

let mut holder = Holder {
    iter: StepIter::new(1, 3),
    counter: Counter::new(5),
};
let h1 = holder.iter.next();
let h2 = holder.iter.next();
let h3 = holder.iter.next();
let h4 = holder.counter.bump(3);
let h5 = holder.counter.get();

a == 4
    && b == 10
    && c == Some(10)
    && h1 == Some(1)
    && h2 == Some(2)
    && h3 == None
    && h4 == 8
    && h5 == 8
"#;
    assert_backends(source);
}

#[test]
fn native_range_iterator_and_collection_fields_borrow_place_without_moving() {
    let source = r#"
#[derive(Clone)]
struct BoxedCounter {
    value: i32,
}

impl BoxedCounter {
    fn new(value: i32) -> BoxedCounter {
        BoxedCounter { value: value }
    }

    fn read(&self) -> i32 {
        self.value
    }
}

struct RangeHolder {
    range: Range<i32>,
    items: Vec<i32>,
}

fn make_holder() -> RangeHolder {
    let mut items = Vec::new();
    items.push(40);
    items.push(50);
    RangeHolder {
        range: 10..12,
        items: items,
    }
}

let mut holder = make_holder();
let r1 = holder.range.next();
let r2 = holder.range.next();
let r3 = holder.range.next();
holder.items.push(60);
let len_after_push = holder.items.len();

let temp_field_iter = make_holder().items.into_iter().next();
let temp_range_next = (1..4).next();
let temp_clone_val = BoxedCounter::new(99).clone().read();

r1 == Some(10)
    && r2 == Some(11)
    && r3 == None
    && len_after_push == 3
    && temp_field_iter == Some(40)
    && temp_range_next == Some(1)
    && temp_clone_val == 99
"#;
    assert_backends(source);
}

#[test]
fn immutable_bindings_still_reject_mut_receiver_across_backends() {
    assert_backends_reject(
        r#"
struct Counter { value: i32 }
impl Counter {
    fn bump(&mut self) -> i32 {
        self.value = self.value + 1;
        self.value
    }
}
let c = Counter { value: 1 };
c.bump();
"#,
        "mutable",
    );

    assert_backends_reject(
        r#"
let mut values = Vec::new();
values.push(1);
let iter = values.into_iter();
iter.next();
"#,
        "mutable",
    );

    assert_backends_reject(
        r#"
struct Holder { items: Vec<i32> }
let holder = Holder { items: Vec::new() };
holder.items.push(1);
"#,
        "mutable",
    );
}

#[test]
fn signed_min_suffixed_inferred_const_and_match_literals_match_across_backends() {
    let isize_min_mag = isize::MIN.unsigned_abs();
    let source = format!(
        r#"
const MIN_I8: i8 = -128;
const MIN_I16: i16 = -32768;
const MIN_I32: i32 = -2147483648;
const MIN_I64: i64 = -9223372036854775808;
const MIN_I128: i128 = -170141183460469231731687303715884105728;
const MIN_ISIZE: isize = -{isize_min_mag};
const NEG_F64: f64 = -1.5;

fn check_i8(v: i8) -> bool {{ v == i8::MIN }}
fn check_i16(v: i16) -> bool {{ v == i16::MIN }}
fn check_i32(v: i32) -> bool {{ v == i32::MIN }}
fn check_i64(v: i64) -> bool {{ v == i64::MIN }}
fn check_i128(v: i128) -> bool {{ v == i128::MIN }}
fn check_isize(v: isize) -> bool {{ v == isize::MIN }}

let default_i32 = -2147483648;
let inferred_i8: i8 = -128;
let inferred_i16: i16 = -32768;
let inferred_i64: i64 = -9223372036854775808;
let inferred_i128: i128 = -170141183460469231731687303715884105728;
let inferred_isize: isize = -{isize_min_mag};

let suffixed_ok = -128i8 == i8::MIN
    && -32768i16 == i16::MIN
    && -2147483648i32 == i32::MIN
    && -9223372036854775808i64 == i64::MIN
    && -170141183460469231731687303715884105728i128 == i128::MIN
    && -{isize_min_mag}isize == isize::MIN;

let inferred_ok = default_i32 == i32::MIN
    && inferred_i8 == i8::MIN
    && inferred_i16 == i16::MIN
    && inferred_i64 == i64::MIN
    && inferred_i128 == i128::MIN
    && inferred_isize == isize::MIN
    && check_i8(-128)
    && check_i16(-32768)
    && check_i32(-2147483648)
    && check_i64(-9223372036854775808)
    && check_i128(-170141183460469231731687303715884105728)
    && check_isize(-{isize_min_mag});

let const_ok = MIN_I8 == i8::MIN
    && MIN_I16 == i16::MIN
    && MIN_I32 == i32::MIN
    && MIN_I64 == i64::MIN
    && MIN_I128 == i128::MIN
    && MIN_ISIZE == isize::MIN
    && NEG_F64 == -1.5;

let match_ok = match i8::MIN {{ -128i8 => true, _ => false }}
    && match i16::MIN {{ -32768i16 => true, _ => false }}
    && match i32::MIN {{ -2147483648i32 => true, _ => false }}
    && match i64::MIN {{ -9223372036854775808i64 => true, _ => false }}
    && match i128::MIN {{ -170141183460469231731687303715884105728i128 => true, _ => false }}
    && match i128::MIN {{ -170141183460469231731687303715884105728 => true, _ => false }}
    && match isize::MIN {{ -{isize_min_mag}isize => true, _ => false }};

suffixed_ok && inferred_ok && const_ok && match_ok
"#
    );
    assert_backends(&source);
}

#[test]
fn negative_literal_folding_preserves_precedence_double_neg_and_user_neg() {
    let source = r#"
use core::ops::Neg;

struct Vec2 {
    x: i32,
    y: i32,
}

impl Neg for Vec2 {
    type Output = Vec2;

    fn neg(self) -> Vec2 {
        Vec2 { x: -self.x, y: -self.y }
    }
}

let v = -Vec2 { x: 3, y: -4 };
let user_neg_ok = v.x == -3 && v.y == 4;

// Postfix `.abs()` binds tighter than unary `-`: `-128.abs()` == `-(128.abs())` == `-128`.
let prec_ok = -128.abs() == -128 && (-128).abs() == 128;

// Double negation evaluates the outer unary Neg operator.
let double_neg_ok = --128 == 128 && (1 - -128) == 129;

user_neg_ok && prec_ok && double_neg_ok
"#;
    assert_backends(source);
}

#[test]
fn invalid_signed_min_and_negative_literals_reject_consistently_across_backends() {
    for (source, expected) in [
        ("let x = 128i8;", "i8 literal is out of range"),
        ("let x = 32768i16;", "i16 literal is out of range"),
        ("let x = 2147483648i32;", "i32 literal is out of range"),
        (
            "let x = 9223372036854775808i64;",
            "i64 literal is out of range",
        ),
        (
            "let x = 170141183460469231731687303715884105728i128;",
            "i128 literal is out of range",
        ),
        (
            "let x = 170141183460469231731687303715884105728;",
            "integer literal is out of range",
        ),
        ("let x = 1i8 - 128i8;", "i8 literal is out of range"),
        ("let x = -128i8.abs();", "i8 literal is out of range"),
        (
            "match 0i8 { 128i8 => true, _ => false }",
            "i8 literal is out of range",
        ),
        ("let x: i8 = -129;", "outside the `i8` range"),
        ("let x: u8 = -1;", "outside the `u8` range"),
        ("let x: i8 = -(128);", "outside the `i8` range"),
        ("let x = --128i8;", "overflow"),
    ] {
        assert_backends_reject(source, expected);
    }

    // `-1u8` stays unary Neg on `u8`, rejected because `u8` does not implement `Neg`.
    assert_backends_reject("let x = -1u8;", "Neg");
}
