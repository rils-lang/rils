---
name: rils-scripting
description: Write, review, refactor, diagnose, precompile, and embed Rils (.rils/.rilsbc) scripts using the language's current concrete numeric types, explicit move/Clone ownership, lexical references, modules, traits, collections, Result-based errors, bytecode VM, C API, and C# facade. Use for Rils gameplay or application logic, multi-file module compilation, bytecode packaging, and integration with embedded hosts such as Unity without inventing unavailable bindings.
---

# Rils Scripting

## Establish the project contract

1. Read the nearest `AGENTS.md` and project documentation before editing.
2. Search existing `.rils` files to learn naming, module layout, entry points, and conventions.
3. Locate the host API declaration, generated binding file, or examples before calling Unity or other host functions.
4. Treat APIs not present in those sources as unavailable. Propose the missing binding separately instead of fabricating it in Rils.
5. Determine the Rils version used by the project. Use [references/language-0.5.md](references/language-0.5.md) as the bundled 0.5 baseline; prefer project-local documentation (`docs/language/`) when it is newer.
6. Determine whether the host consumes source, an in-memory module, or a `.rilsbc` artifact. Do not assume a runtime file layout when the host uses bundles.

Useful discovery commands:

```console
rg --files -g "*.rils" -g "AGENTS.md" -g "*rils*"
rg -n "host|binding|module|capability|pub fn|\.rils" .
```

## Write idiomatic Rils

- Use explicit parameter and return types at public/module boundaries.
- Use concrete scalar names (`i8` through `i128`, `u8` through `u128`, `isize`, `usize`, `f32`, `f64`, and `char`), `&str` for string slices/literals, and `string` for owned UTF-8 strings (`"lit".to_string()`, `string::from("lit")`, or `format!(...)`). Do not use removed `int`, `float`, or `Array<T>` names, and do not concatenate bare `&str` literals with `+` (use `format!(...)` or `owned_string + &str`).
- Use `std::fs` with `&str` paths/content and `core::num::{TryFromIntError, TryFromFloatError}` for `try_from` / `try_from_f32` / `try_from_f64`.
- Keep Unity-facing functions small and move reusable logic into ordinary typed functions and owned data types.
- Use the final expression of a block or function as its value; add a semicolon only when discarding that value.
- Model missing data with `Option<T>` and failures with `Result<T, E>`; never use `nil` or exceptions.
- Use `match` when handling all variants. Use `?` only inside a compatible `Result`-returning function.
- Use precise `fn(A) -> R` function types for callbacks; reserve `function` for compatibility with an opaque native callable.
- Use `pub` only for declarations that must cross a module boundary.
- Prefer stable, coarse-grained host calls over many small calls inside per-frame loops.

## Preserve ownership and references

- Assume assignment, argument passing, return, and owning iteration move every non-Copy value (user `struct`/`enum` types require explicit `#[derive(Clone, Copy)]` or `impl Copy` to be `Copy`).
- Call `value.clone()` only when an independent owned copy is required; do not insert cloning merely to silence an ownership error without checking the data flow.
- Use `&T` (`Copy + Clone`) and `&mut T` (`!Copy + !Clone`) as lexical local references with Rust-style exclusive mutable borrowing (Aliasing XOR Mutability), NLL last-use release, implicit/explicit reborrow, and disjoint `struct`/tuple field split borrows.
- Never return a reference to a local value, capture a reference in a closure, declare direct `&T`/`&mut T` fields on non-generic structs/enums, or place a reference in a global/static. Parameter references may be returned, and references may live inside tuples, arrays, `Option`, `Result`, `Vec`, `HashMap` values, or generic structs/enums within the referent's lexical scope.
- Use `.iter()` (or `str::{chars, bytes, split, lines}`) for borrowed iteration when the collection or `string` must remain available; `for item in collection` consumes via `into_iter()`.
- Do not move, mutate, or replace an owner while one of its places or borrowed iterators has an active reference.

Read [references/language-0.5.md](references/language-0.5.md) before implementing nontrivial ownership, trait, iterator, macro, or module behavior.

## Integrate with Unity safely

Read [references/unity-host-boundary.md](references/unity-host-boundary.md) when a task touches Unity lifecycle functions, engine objects, hot reload, persistence, or performance.
Read [references/bytecode-and-csharp.md](references/bytecode-and-csharp.md) when a task touches `.rilsbc`, AssetBundle/Addressables, `rils_capi`, native plugin layout, P/Invoke, or `Rils.CSharp`.

- Keep engine objects behind project-defined opaque handles or host types; do not assume raw C# or native object access.
- Keep references and VM-local closures out of reload-persistent state.
- Represent reload-persistent state using owned structs, enums, arrays, `Vec`, `Option`, and `Result` values supported by the host serializer.
- Do not assume lifecycle names such as `start` or `update`; follow the project's declared entry-point contract exactly.
- Do not expose filesystem or other capabilities unless the host manifest explicitly grants them.
- Prefer `RilsRuntime.LoadBytecode(byte[])` for bundled Unity assets. Keep offline compilation separate from runtime loading.

## Validate changes

1. Run the project's documented Rils analyzer, check, or test command.
2. If working in the Rils source repository, run a script with `cargo run -p rils_cli -- path/to/script.rils` and add an example or automated test when changing reusable language behavior.
3. For bytecode packaging changes, exercise `rils compile` (plus `--strip` and `--cache-dir` when relevant), `rils verify`, and `rils run`; test corrupt or incompatible input as well as a valid round trip.
4. For C ABI / C# facade or Unity integration changes, work in the dedicated downstream repositories (`rils-lang/rils-capi` and `rils-lang/RilsForUnity`), regenerate bindings with `--check`, build the facade, and run its managed/native smoke test.
5. If the Unity project owns validation, run its EditMode or PlayMode tests and confirm diagnostics retain the `.rils` file and source span.
6. Exercise both the success path and relevant `None`/`Err`, move, and reload paths.
7. Report validation that could not be run; never claim that unregistered host bindings compile.

## Avoid unsupported Rust syntax

Do not introduce explicit lifetime parameters, direct reference fields on non-generic structs/enums, `dyn Trait`, `where` clauses, associated constants, user blanket impls, specialization, dual turbofish `Owner::<T>::method::<U>`, pattern guards, `|` patterns, `@` bindings, or `..` struct rest patterns. Check project-local language documentation (`docs/language/`) before using newer additions.
