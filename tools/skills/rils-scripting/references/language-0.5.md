# Rils 0.5 language baseline

Use this reference when writing or reviewing `.rils` files. Project-local language documentation (`docs/language/`) takes precedence if the host uses a newer Rils release.

## Core forms

```rust
struct Counter { value: i32 }

impl Counter {
    fn increment(&mut self) {
        self.value = self.value + 1;
    }
}

fn calculate(input: i32) -> Result<i32, &str> {
    if input < 0 {
        Err("input must be non-negative")
    } else {
        Ok(input * 2)
    }
}

fn run(counter: &Counter) -> Result<i32, &str> {
    let output = calculate(counter.value)?;
    Ok(output)
}

let mut counter = Counter { value: 0 };
counter.increment();
let output = run(&counter).unwrap();
```

Blocks, `if`, `match`, and `loop` are expressions (`while`/`for` also support `break value` inside value-producing blocks). A trailing semicolon changes an expression result to `()`.

Primitive and common types:

- `()`, `bool`, `char`, `&str` (string slice, `Copy + Clone`), `string` (owned UTF-8 string, `!Copy`)
- signed integers `i8`, `i16`, `i32`, `i64`, `i128`, `isize`
- unsigned integers `u8`, `u16`, `u32`, `u64`, `u128`, `usize`
- floating-point types `f32`, `f64`
- `Option<T>` with `Some(value)` and `None`
- `Result<T, E>` with `Ok(value)` and `Err(error)`
- `(A, B)`, `[T; N]`, `&[T]` / `&mut [T]`
- `Vec<T>`, `VecDeque<T>`, `BinaryHeap<T>`, `HashMap<K, V>`, `HashSet<T>`, `BTreeMap<K, V>`, `BTreeSet<T>`
- `Box<T>`, `Rc<T>`, `Weak<T>`, `Cell<T>`, `RefCell<T>`, `Range<T>`, `Iter<T>`
- `fn(A, B) -> R` and compatibility type `function`
- named `struct` and `enum` types, plus `type Alias<T = Default> = ...;`

The former `int`, `float`, and `Array<T>` names are removed. An unconstrained integer literal defaults to `i32` and an unconstrained floating literal defaults to `f64`. Index and collection-length contexts infer `usize`; `len()` returns `usize`.

Fallible numeric conversions use `core::num::{TryFromIntError, TryFromFloatError}`:
- `T::try_from(int_val) -> Result<T, TryFromIntError>` (`Underflow` / `Overflow`)
- `T::try_from_f32(f) -> Result<T, TryFromFloatError>` and `T::try_from_f64(f) -> Result<T, TryFromFloatError>` (`Nan` / `Infinite` / `OutOfRange`)
- `f32`/`f64` provide `to_f32`, `to_f64`, `to_bits`, and `from_bits`.

There is no `nil`. Annotate an otherwise unconstrained `None`, such as `let item: Option<i32> = None;`.

## Strings (`&str` vs `string`)

- String literals `"..."` have static `&str` type (`Copy + Clone`, zero heap allocation, valid in `const`/`static`, `match` patterns, return values, and closures).
- Create owned `string` with `"lit".to_string()`, `string::from("lit")`, `string::new()`, or `format!(...)`.
- Concatenate with `owned_string + &str` (also accepts `owned_string + &other_string`) or `format!("{}{}", a, b)`. Bare `"a" + "b"` is invalid.
- `&string` coerces to `&str` at parameter, annotated `let`, assignment, and return sites.
- Read-only `core::str::str` methods work on both `&str` and `string`: `trim*`/`strip_*`/`split_once`/`get` return zero-copy `&str` (or `Option`), `split`/`lines`/`chars`/`bytes` return borrowed iterators bound to receiver's borrow source (`Iter<&str>` / `Iter<char>` / `Iter<u8>`), and `to_lowercase`/`to_uppercase`/`replace`/`repeat`/`to_string` allocate a new `string`.
- `string` keys in `HashMap`/`BTreeMap`/`HashSet`/`BTreeSet` accept `&str` (and `&string`) for zero-allocation `contains_key`/`contains`/`get_cloned`/`remove`; `std::fs` paths and text arguments take `&str`.

## Ownership and `Copy`

`()`, `bool`, every concrete integer/float type, `char`, `&T`, `&str`, tuples/arrays of `Copy` elements, and `Option`/`Result` of `Copy` payloads are `Copy`. User `struct` and `enum` types are **not** automatically `Copy`; opt in explicitly with `#[derive(Clone, Copy)]` or `impl Copy`.

Owned `string`, collections, closures, `&mut T`, and non-Copy user types move by default:

```rust
let text = "hello".to_string();
let moved = text;
// text is no longer usable

let source = "world".to_string();
let copied = source.clone();
```

## References (Exclusive `&mut T` + NLL)

`&T` (`Copy + Clone`) is a lexical shared reference and `&mut T` (`!Copy + !Clone`) is a lexical exclusive mutable reference enforcing Rust-style Aliasing XOR Mutability:

- Within an active borrow lifetime, a place may have any number of `&T` **or** at most one `&mut T`.
- NLL releases dead references at their last use (releasing runtime leases in lockstep), enabling sequential mutable borrows in the same scope.
- Implicit and explicit reborrowing (`let r2: &mut i32 = r1;`, `let r2 = &mut *r1;`, passing `r1` to `fn(&mut i32)` or `fn(&i32)`) temporarily freezes the parent reference until the child reborrow's last use.
- Disjoint `struct` and tuple fields may be mutably borrowed simultaneously (`&mut p.x` and `&mut p.y`). Array and `Vec` index borrows are checked conservatively on the whole collection.

```rust
fn add(value: &mut i32, amount: i32) {
    *value = *value + amount;
}

let mut total = 0;
let r = &mut total;
add(r, 20);
add(r, 22);
// `r` is released at its last use (NLL), so `total` is readable again:
assert!(total == 42);
```

References cannot be captured by closures, stored in globals/statics, or returned if derived from a local value. References derived from function parameters may be returned. References may be stored inside tuples, arrays, `Option`, `Result`, `Vec`, `HashMap` values, and generic `struct`/`enum` instances within the referent's lexical scope (direct `&T`/`&mut T` fields on non-generic struct/enum declarations remain forbidden).

## Control flow and collections

Use `while`, `loop`, or `for`. `break value` gives a loop a result and `continue` starts the next iteration. `start..end` is an integer half-open range.

- `for value in collection` consumes the collection (`into_iter()`).
- `for value in collection.iter()` borrows elements (`&T` or `(&K, &V)`) without moving or cloning the collection.
- `Iterator` provides `next`, `nth`, `count`, `last`, `take`, `skip`, `rev`, `enumerate`, `map`, `filter`, `filter_map`, `fold`, `for_each`, `any`, `all`, `find`, `position`, and `collect_vec`.

## Data and matching

Structs use named fields (with module visibility: private by default, `pub`, `pub(crate)`, `pub(super)`, `pub(in path)`). Enums support unit, tuple, and record variants:

```rust
enum Message {
    Quit,
    Move(i32, i32),
    Write { text: string },
}

fn describe(message: &Message) -> &str {
    match message {
        Message::Quit => "quit",
        Message::Move(x, y) => if *x == *y { "diagonal" } else { "move" },
        Message::Write { text } => text.as_str(),
    }
}
```

Known `bool`, `Option`, `Result`, and `enum` matches are checked for exhaustiveness. Matching `&record` / `&mut record` borrows fields in place. Record patterns must list every field; `..`, guards, or-patterns, and `@` bindings are unavailable.

## Methods, traits, generics, and derives

- Receivers are `self`, `mut self`, `&self`, or `&mut self`. Inherent methods take priority; use UFCS (`Trait::method(...)` or `<Type as Trait>::method(...)`) when multiple traits provide the same method.
- Supported: generic functions (including local generic functions), generic structs/enums/traits/type aliases, default type parameters on type/trait declarations, `const N: usize` array parameters, explicit turbofish (`make::<i32>()`), conditional trait impls (`impl<T: Clone> Clone for Wrapper<T>`), trait default method bodies, supertraits, associated types, and `#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]`.
- Orphan rule: inherent `impl` on built-in or host types is forbidden; extend them with a local trait `impl`.
- Unavailable: trait objects (`dyn Trait`), `where` clauses, explicit lifetime parameters, associated constants, user blanket impls, specialization, and dual turbofish `Owner::<T>::method::<U>`.

## Functions and closures

Nested `fn` declarations form lexical closures and may capture owned bindings. References cannot be captured. Non-closure function values (top-level/module/stdlib/host functions) do not capture the enclosing scope.

## Modules, projects, and macros

- Configured projects use `rils.toml` (`src/` module tree, `[dependencies]`, `pub use` re-exports, `crate::`/`self::`/`super::` paths, grouped imports `use m::{A, B as C}`, and glob imports `use m::*`). Standalone files still support `mod name;` (`name.rils` / `name/mod.rils`).
- Executable statements are only allowed in script entry files; library files and inline `mod name { ... }` accept declarations (`fn`, `struct`, `enum`, `trait`, `impl`, `type`, `const`, `static`, `static mut`, `use`, `mod`, `macro`).
- Standard hierarchy: `core`, `std`, and `prelude`. IO and filesystem failures return `Result<T, std::io::Error>` and require host capabilities.
- Built-in macros: `format!`, `print!`, `println!`, and `assert!` (compile-time format-string validation; arguments after the format template are temporarily borrowed). User token-tree macros (`macro name { ($x:expr) => { ... } }`) support `expr`, `lit`, and `ident` captures, repetition, and max expansion depth 64 (non-hygienic).
