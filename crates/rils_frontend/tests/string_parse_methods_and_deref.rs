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
fn string_parse_methods_and_deref_accept_valid_programs() {
    let source = r#"
use core::num::{ParseFloatError, ParseIntError};
use core::ops::Deref;
use core::str::{FromStr, ParseBoolError, ParseCharError};

struct Pair {
    x: i32,
    y: i32,
}

impl FromStr for Pair {
    type Err = ParseIntError;

    fn from_str(s: &str) -> Result<Pair, ParseIntError> {
        let Some((left, right)) = s.split_once(",") else {
            return Err(ParseIntError::InvalidDigit);
        };
        let x: i32 = left.trim().parse()?;
        let y: i32 = right.trim().parse()?;
        Ok(Pair { x: x, y: y })
    }
}

struct AppError {
    code: i32,
}

impl From<ParseIntError> for AppError {
    fn from(_err: ParseIntError) -> AppError {
        AppError { code: 1 }
    }
}

struct Text {
    inner: string,
}

impl Deref for Text {
    type Target = str;

    fn deref(&self) -> &str {
        self.inner.as_str()
    }
}

fn len_via_deref<T: Deref<Target = str>>(value: &T) -> usize {
    value.len()
}

fn static_bytes() -> &[u8] {
    "abc".as_bytes()
}

fn parse_sum(a: &str, b: &str) -> Result<i32, ParseIntError> {
    let x: i32 = a.parse()?;
    let y: i32 = FromStr::from_str(b)?;
    Ok(x + y)
}

fn to_app_err(e: ParseIntError) -> AppError {
    AppError::from(e)
}

fn parse_into_app_error(s: &str) -> Result<i32, AppError> {
    let n: i32 = s.parse::<i32>().map_err(to_app_err)?;
    Ok(n)
}

fn keep_ascii(ch: char) -> bool {
    ch != '!'
}

fn main() {
    let a: Result<i32, ParseIntError> = "42".parse();
    let b = "42".parse::<i32>();
    let c: Result<f64, ParseFloatError> = "3.5".parse();
    let d: Result<bool, ParseBoolError> = "true".parse();
    let e: Result<char, ParseCharError> = "中".parse();
    let f: Result<string, ()> = "hello".parse();
    let g = "10, 20".parse::<Pair>();
    let h: Result<Pair, ParseIntError> = "1,2".parse();
    let i = i32::from_str("7");
    let j = f64::from_str("1.25");
    let _ = (a, b, c, d, e, f, g, h, i, j, parse_sum("1", "2"), parse_into_app_error("3"));

    let mut owned = string::with_capacity(32usize);
    owned.reserve(16usize);
    let _cap: usize = owned.capacity();
    owned.push_str("prefix_hello world!");
    let _popped: Option<char> = owned.pop();
    owned.insert(0usize, '!');
    owned.insert_str(1usize, "ok:");
    let _removed: char = owned.remove(0usize);
    let _tail: string = owned.split_off(3usize);
    owned.truncate(2usize);
    owned.retain(keep_ascii);
    owned.shrink_to_fit();

    let s = string::from("prefix_a,b,c");
    let slice: &str = &*s;
    let derefed: &str = Deref::deref(&s);
    let _n: usize = len_via_deref(&s);
    let _parsed: Result<string, ()> = s.parse();
    let _bytes: &[u8] = s.as_bytes();
    let _sb: &[u8] = static_bytes();
    let _ws: Vec<&str> = s.split_whitespace().collect();
    let _rs: Vec<&str> = s.rsplit(",").collect();
    let _ro: Option<(&str, &str)> = s.rsplit_once(",");
    let _ci: Vec<(usize, char)> = s.char_indices().collect();
    let _mi: Vec<(usize, &str)> = s.match_indices(",").collect();
    let _b1: bool = s.is_char_boundary(0usize);
    let _b2: usize = s.floor_char_boundary(1usize);
    let _b3: usize = s.ceil_char_boundary(1usize);
    let _ = (slice, derefed);

    // Receiver-only borrow preserved across Deref<Target = str>
    let stripped = {
        let pat = string::from("prefix_");
        s.strip_prefix(&pat)
    };
    let split_tail = {
        let delim = string::from(",");
        s.rsplit_once(&delim)
    };
    let _ = (stripped, split_tail);

    let custom = Text { inner: string::from("99") };
    let custom_slice: &str = &*custom;
    let _cn: usize = len_via_deref(&custom);
    let _cp: Result<i32, ParseIntError> = custom.parse();
    let _cb: &[u8] = custom.as_bytes();
    let _ = custom_slice;
}
"#;
    let diags = diagnostics(source);
    assert!(
        diags.is_empty(),
        "expected no diagnostics for valid program, got:\n{}",
        diags.join("\n")
    );
}

#[test]
fn string_parse_methods_and_deref_reject_invalid_bounds_and_types() {
    let cases = [
        (
            "parse non-FromStr turbofish",
            r#"fn f() { let _ = "42".parse::<Vec<i32>>(); }"#,
            "FromStr",
        ),
        (
            "parse non-FromStr via try",
            r#"use core::num::ParseIntError; fn f() -> Result<(), ParseIntError> { let _: Vec<i32> = "42".parse()?; Ok(()) }"#,
            "FromStr",
        ),
        (
            "parse wrong error type annotation",
            r#"use core::num::ParseFloatError; fn f() { let _: Result<i32, ParseFloatError> = "42".parse(); }"#,
            "ParseIntError",
        ),
        (
            "parse ambiguous without annotation or turbofish",
            r#"fn f() { let _ = "42".parse(); }"#,
            "infer",
        ),
        (
            "parse wrong turbofish arity",
            r#"fn f() { let _ = "42".parse::<i32, f64>(); }"#,
            "expects 1 type arguments, found 2",
        ),
        (
            "dereference string in value position",
            r#"fn f() { let s = string::from("hi"); let _ = *s; }"#,
            "cannot dereference unsized type `str`",
        ),
        (
            "mutably borrow dereferenced string",
            r#"fn f() { let mut s = string::from("hi"); let _ = &mut *s; }"#,
            "cannot dereference unsized type `str`",
        ),
    ];
    for (label, source, expected) in cases {
        let diags = diagnostics(source);
        assert!(
            diags.iter().any(|d| d.contains(expected)),
            "[{label}] expected diagnostic containing `{expected}`, got: {diags:?}"
        );
    }
}

#[test]
fn string_parse_methods_and_deref_enforce_borrows_and_escapes() {
    let cases = [
        (
            "return local as_bytes",
            r#"fn f() -> &[u8] { let s = string::from("hi"); s.as_bytes() }"#,
            "cannot be returned",
        ),
        (
            "escape local as_bytes from block",
            r#"fn f() { let _b = { let s = string::from("hi"); s.as_bytes() }; }"#,
            "outlive",
        ),
        (
            "mutate string while as_bytes borrowed",
            r#"fn f() { let mut s = string::from("hi"); let b = s.as_bytes(); s.push('!'); let _ = b[0usize]; }"#,
            "borrow",
        ),
        (
            "mutate string while &*s borrowed",
            r#"fn f() { let mut s = string::from("hi"); let r: &str = &*s; s.push('!'); let _ = r.len(); }"#,
            "borrow",
        ),
        (
            "mutate string while rsplit iterator borrowed",
            r#"fn f() { let mut s = string::from("a,b"); let mut it = s.rsplit(","); s.push('c'); let _ = it.next(); }"#,
            "borrow",
        ),
        (
            "escape local char_indices iterator",
            r#"fn f() -> core::iter::Iter<(usize, char)> { let s = string::from("hi"); s.char_indices() }"#,
            "cannot be returned",
        ),
        (
            "mutate immutable string via pop",
            r#"fn f() { let s = string::from("hi"); let _ = s.pop(); }"#,
            "immutable",
        ),
        (
            "mutate immutable string via truncate",
            r#"fn f() { let s = string::from("hi"); s.truncate(1usize); }"#,
            "immutable",
        ),
    ];
    for (label, source, expected) in cases {
        let diags = diagnostics(source);
        assert!(
            diags
                .iter()
                .any(|d| d.to_lowercase().contains(&expected.to_lowercase())),
            "[{label}] expected diagnostic containing `{expected}`, got: {diags:?}"
        );
    }
}
