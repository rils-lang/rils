# Bytecode and C# embedding

Use this reference for `.rilsbc`, `rils_capi`, `Rils.CSharp`, or Unity asset packaging. Treat repository-local API
and format documentation as authoritative when newer.

## Choose the input boundary

- Use `rils::compile(source)` only for source already held in memory. It performs no implicit file access.
- Use `rils::compile_file(path)` for standalone scripts (`mod name;`) or `rils.toml` projects (`src/` module graph + `[dependencies]`); use `IncrementalCompiler` / `compile_file_cached` / `compile_library_cached` when persistent `.rilsbc`/`.rilslib`/`.rilsmir` caching is needed.
- Compile `.rils` offline for a release build (optionally with `--strip`), then package only the resulting `.rilsbc` when source distribution is unnecessary.
- Load bundled data from bytes. Do not unpack an AssetBundle or Addressables asset merely to recreate a source tree.

CLI workflow:

```console
rils compile scripts/main.rils -o scripts/main.rilsbc
rils compile --cache-dir .rils-cache --strip scripts/main.rils -o scripts/main.rilsbc
rils library compile --cache-dir .rils-cache path/to/lib -o lib.rilslib
rils verify scripts/main.rilsbc
rils run scripts/main.rilsbc
```

Rust hosts use `BytecodeModule::to_bytes` / `to_stripped_bytes` / `from_bytes` or `write_file` / `read_file`, then link once with `BytecodeModule::link(&host) -> LinkedBytecode` and run reusable `VmInstance` / zero-boxing `TypedFn<Args, Ret>` calls (with optional `#[derive(RilsType, IntoRilsSlot, FromRilsSlot, FromRilsRef)]` via `rils`'s `derive` feature / `rils_host_macros`).

## Respect the experimental format boundary

`.rilsbc` v9 uses an explicit little-endian section container, not Rust enum or memory serialization. It records the
format version, language version, host ABI, target pointer width, required sections (including the canonical type table), and a CRC32 payload checksum.
Loading performs structural limits and the normal bytecode verifier before execution.

Do not describe v9 as cross-version stable. Because it can contain `usize` and `isize`, reject artifacts whose
32/64-bit pointer width differs from the runtime. Recompile artifacts for the target runtime instead of converting
their bytes manually.

Treat bytecode as untrusted input even when it is precompiled. Preserve instruction/call-depth limits and any host
capability checks. Compilation removes parser work from the player but does not make a module inherently trusted.

## Use the C and C# facades

The native library is `rils_capi` (`rils_capi.dll` on Windows). Keep P/Invoke declarations centralized in the
`.NET Standard 2.1` `Rils.CSharp` facade; application and Unity code should not duplicate them.

Use the high-level C# API:

```csharp
using Rils.CSharp;

using var runtime = new RilsRuntime();
using var module = runtime.LoadBytecode(scriptAsset.bytes);
using var instance = module.CreateInstance();
RilsValue result = instance.Execute();
```

Use `LoadBytecodeFile(path)` only when a real file is already the host contract. Development tooling may use
`Compile(source)` or `CompileFile(path)`, but release-time Unity loading should normally use `LoadBytecode(byte[])`.

For Unity Editor compilation, serialize the returned `RilsModule` with `GetBytecode()` or
`WriteBytecodeFile(path)`. The C ABI uses `rils_module_bytecode_size` followed by
`rils_module_write_bytecode`, or the direct `rils_module_write_bytecode_file` path. The memory form writes into a
caller-owned buffer; never add a cross-DLL free requirement for this workflow. Refresh Unity's AssetDatabase after
writing under `Assets`, then mark or move the `.bytes` asset into the project's Addressables group.

The matching C ABI entries are `rils_module_load_bytecode` and `rils_module_load_bytecode_file`. Input slices are
borrowed only for the call. Runtime/module/instance handles are thread-bound, generation-checked, and must be
disposed on their creating thread. A runtime disposes its child handles.

The current cross-boundary value protocol supports unit, bool, concrete integers, `isize`/`usize`, `f32`/`f64`, `char`,
owned UTF-8 strings, named opaque handles, host enums, and Manifest-declared fixed-layout inline values. Collections
and `Option`/`Result` transport remain unavailable; callbacks and persistent instance state are exposed only through
the explicit host APIs that document their lifetime and thread rules.

## Repository layout for C API, C#, and Unity tooling

`rils_capi` and `Rils.CSharp` are maintained in the separate repository `rils-lang/rils-capi`, and the Unity package is maintained in `rils-lang/RilsForUnity`. The main `rils` repository stays host-agnostic and only maintains the core compiler/runtime and Host Contract/Manifest model (`.rilshm` v5); Unity binding generation and checks live in `RilsForUnity` (`python Tools/rils_for_unity.py bindings [--check]`).

When modifying C API or C# facade code inside `rils-lang/rils-capi`, use its binding generator (`--check`), native/C# build, and managed/native smoke test scripts. Never bump crate, analyzer, or plugin versions merely to rebuild local artifacts.
