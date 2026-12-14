use rils_frontend::analysis::analyze;

fn diagnostics(source: &str) -> Vec<String> {
    analyze(source)
        .expect("fixture should lex and parse")
        .diagnostics
        .into_iter()
        .map(|d| {
            let snippet = source.get(d.span.start..d.span.end).unwrap_or("");
            format!("{} @ `{}`", d.message, snippet)
        })
        .collect()
}

#[test]
fn hasher_rust_methods_accept_default_custom_override_and_generic_calls() {
    let source = r#"
use core::hash::{DefaultHasher, Hash, Hasher};

struct MinimalHasher {
    acc: u64,
}

impl Hasher for MinimalHasher {
    fn finish(&self) -> u64 {
        self.acc
    }

    fn write(&mut self, bytes: &[u8]) {
        self.acc = self.acc + bytes.len() as u64;
    }
}

struct CustomHasher {
    acc: u64,
}

impl Hasher for CustomHasher {
    fn finish(&self) -> u64 {
        self.acc
    }

    fn write(&mut self, bytes: &[u8]) {
        self.acc = self.acc + bytes.len() as u64;
    }

    fn write_u64(&mut self, i: u64) {
        self.acc = self.acc + i;
    }

    fn write_length_prefix(&mut self, len: usize) {
        self.acc = self.acc + len as u64;
    }

    fn write_str(&mut self, s: &str) {
        self.acc = self.acc + s.len() as u64;
    }
}

fn feed_generic<H: Hasher>(state: &mut H, owned: &string) {
    state.write(&[1u8, 2u8]);
    state.write_u8(1u8);
    state.write_u16(2u16);
    state.write_u32(3u32);
    state.write_u64(4u64);
    state.write_u128(5u128);
    state.write_usize(6usize);
    state.write_i8(-1i8);
    state.write_i16(-2i16);
    state.write_i32(-3i32);
    state.write_i64(-4i64);
    state.write_i128(-5i128);
    state.write_isize(-6isize);
    state.write_length_prefix(7usize);
    state.write_str("literal");
    state.write_str(owned);
    Hasher::write_u64(state, 9u64);
    H::write_i32(state, -9i32);
    <H as Hasher>::write_str(state, owned);
}

fn main() {
    let owned = string::from("owned");
    let mut std_h = DefaultHasher::new();
    std_h.write_u8(1u8);
    std_h.write_u16(2u16);
    std_h.write_u32(3u32);
    std_h.write_u64(4u64);
    std_h.write_u128(5u128);
    std_h.write_usize(6usize);
    std_h.write_i8(-1i8);
    std_h.write_i16(-2i16);
    std_h.write_i32(-3i32);
    std_h.write_i64(-4i64);
    std_h.write_i128(-5i128);
    std_h.write_isize(-6isize);
    std_h.write_length_prefix(7usize);
    std_h.write_str("hello");
    std_h.write_str(&owned);
    DefaultHasher::write_u64(&mut std_h, 10u64);
    Hasher::write_i32(&mut std_h, -10i32);
    <DefaultHasher as Hasher>::write_str(&mut std_h, &owned);
    feed_generic(&mut std_h, &owned);
    let _ = std_h.finish();

    let mut min_h = MinimalHasher { acc: 0u64 };
    min_h.write_u64(11u64);
    min_h.write_i32(-11i32);
    min_h.write_length_prefix(3usize);
    min_h.write_str(&owned);
    MinimalHasher::write_u64(&mut min_h, 12u64);
    Hasher::write_length_prefix(&mut min_h, 4usize);
    feed_generic(&mut min_h, &owned);
    let _ = min_h.finish();

    let mut custom_h = CustomHasher { acc: 0u64 };
    custom_h.write_u64(13u64);
    custom_h.write_str(&owned);
    custom_h.write_length_prefix(5usize);
    feed_generic(&mut custom_h, &owned);
    let _ = custom_h.finish();
}
"#;
    let errors = diagnostics(source);
    assert!(errors.is_empty(), "unexpected diagnostics: {errors:#?}");
}

#[test]
fn hasher_methods_reject_immutability_type_mismatch_and_invalid_overrides() {
    let cases = [
        (
            "immutable DefaultHasher cannot call write_u64",
            "use core::hash::{DefaultHasher, Hasher}; fn f(h: &DefaultHasher) { h.write_u64(1u64); }",
            "mutable",
        ),
        (
            "immutable custom Hasher cannot call write_str",
            "use core::hash::Hasher; struct H {} impl Hasher for H { fn finish(&self) -> u64 { 0u64 } fn write(&mut self, _b: &[u8]) {} } fn f(h: &H) { h.write_str(\"a\"); }",
            "mutable",
        ),
        (
            "write_u8 rejects u16 argument",
            "use core::hash::{DefaultHasher, Hasher}; fn f(mut h: DefaultHasher) { h.write_u8(1u16); }",
            "u8",
        ),
        (
            "write_length_prefix rejects i32 argument",
            "use core::hash::{DefaultHasher, Hasher}; fn f(mut h: DefaultHasher) { h.write_length_prefix(1i32); }",
            "usize",
        ),
        (
            "write_str rejects integer argument",
            "use core::hash::{DefaultHasher, Hasher}; fn f(mut h: DefaultHasher) { h.write_str(42i32); }",
            "&str",
        ),
        (
            "override with wrong receiver mutability rejected",
            "use core::hash::Hasher; struct H {} impl Hasher for H { fn finish(&self) -> u64 { 0u64 } fn write(&mut self, _b: &[u8]) {} fn write_u64(&self, _i: u64) {} }",
            "write_u64",
        ),
        (
            "override with wrong parameter type rejected",
            "use core::hash::Hasher; struct H {} impl Hasher for H { fn finish(&self) -> u64 { 0u64 } fn write(&mut self, _b: &[u8]) {} fn write_u64(&mut self, _i: u32) {} }",
            "write_u64",
        ),
        (
            "non-Hasher type cannot call write_u64",
            "struct Plain {} fn f(mut p: Plain) { p.write_u64(1u64); }",
            "write_u64",
        ),
    ];

    for (label, source, expected) in cases {
        let errors = diagnostics(source);
        assert!(
            !errors.is_empty(),
            "{label}: expected diagnostics, got none"
        );
        assert!(
            errors
                .iter()
                .any(|e| e.to_lowercase().contains(&expected.to_lowercase())),
            "{label}: expected diagnostic mentioning `{expected}`, got {errors:#?}"
        );
    }
}
