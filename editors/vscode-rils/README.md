# Rils for Visual Studio Code

This extension provides syntax highlighting and language intelligence through
`rils-analyzer`. Published platform-specific VSIX packages include the matching
Analyzer executable, so users do not need to install it separately.

Version 0.5 follows the Rils 0.5 language version. Its TextMate grammar covers
the implemented declarations, generics and trait bounds, trait implementations,
nominal types and variants, pattern matching, function types, and function-like
macro syntax. It also highlights ownership operations and local `&T`/`&mut T`
references, built-in traits, and iterator-based `for value in iterable` loops.
It also covers generic type aliases, associated types, and `start..end` ranges.
Current syntax highlighting also recognizes `char` literals and escapes, typed
`f32`/`f64` literals with or without a decimal point, `#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]`,
supertraits, scoped `pub(...)` visibility, `const`/`static` declarations, and standard library collections and wrappers.
Trait highlighting includes UFCS and fully qualified `<Type as Trait>::Item` paths.
The grammar also recognizes tuple fields, fixed-array/`Vec<T>` types, collection literals, and
field/index place syntax such as `value.0`, `value.field`, and `value[index]`.
The language server resolves explicit UFCS calls to their trait method declarations and traverses
both the owner and index expressions for diagnostics, references, hover, and semantic tokens.
It discovers `rils.toml`, indexes only its configured `src` roots, and maps files to stable module paths for
cross-file navigation and completion. Without a project file it falls back to workspace-wide `.rils` indexing.
Project-aware completion and navigation understand wildcard imports and recursively grouped imports, including
incomplete `use crate::module::{...` trees while they are being typed.
Language intelligence is provided by `rils-analyzer`. Static diagnostics cover names, basic type
compatibility, match/control flow, ownership, moves, mutability, and local-reference escape rules.
Definite semantic failures are errors; unreachable statements and match arms are warnings.

## Host Manifest and completion

Set `rils.hostManifest.path` to a verified binary `.rilshm` file, using either an absolute path or a path relative
to the workspace folder. When the setting is empty, the Analyzer reads `[host].manifest` from `rils.toml`, then
checks conventional names at the project and configured script roots. Settings and manifest changes reload
the affected host environments without requiring a window reload.

The project convention is `.rils/manifest/**/*.rilshm`. Every fragment is verified and merged into one logical
contract per project; an explicitly configured `rils.hostManifest.path` overrides only the project at that
workspace folder, not nested or unrelated projects. Nested projects use their own `rils.toml`. Host names and
signatures can differ between projects. Loose files and the shared standard library do not inherit these contracts.

The Analyzer uses the contract for diagnostics and type checking. Typing a qualified module path followed by
`::`, for example `unity_engine::math::`, lists its accessible host functions and child modules. Pressing
`Ctrl+Space` also requests the same candidates when automatic trigger characters are disabled. Completion items
show the function signature and required capability. Module aliases such as
`use unity_engine::math as math; math::` are supported.

Host enum completion shows each variant's raw value and underlying integer type. Flags enums are identified by
their `BitFlags` implementation, and hover distinguishes host enum types from ordinary structs. Methods declared
in a local Rils trait `impl` for a host enum or another host type are included in receiver member completion.

Project modules use the same completion flow. After `crate::`, `self::`, `super::`, a module path, or a
`use` alias, the Analyzer lists child modules and public declarations from the target `.rils` file.
Unqualified completion also offers visible local variables and parameters, functions, types, traits, modules,
enum variants, macros, and language keywords. Receiver completion includes struct and enum fields alongside
methods, with `:`, `.`, `::`, `#`, `!`, and whitespace trigger characters enabled for the Rils language.

Changes to `.rilshm` and `rils.toml` inside workspace folders, plus explicitly configured external Manifest files,
are watched by the extension. The Analyzer rediscovers manifests and republishes diagnostics. Malformed replacements
keep that project's previous valid contract and show an error; other projects still update. Files outside the
workspace referenced only by `rils.toml` require an explicit refresh notification or an Analyzer restart.
Opening a source file discovers its enclosing project even in a window without a workspace folder. Restart
after changing workspace folders or source roots to rescan the entire workspace. See [Analyzer host contexts](../../docs/analyzer.md#项目宿主契约)
for the scoped LSP configuration and migration from the old global `hostManifestPaths` option.

Generate the runtime manifest explicitly from a JSON tool input when needed:

```console
rils host-manifest compile host-contract.json -o rils-host.rilshm
```

## Development

To validate and package the extension into `dist/` from the repository root:

```console
rils run tools/rils-scripts -- release-vscode
```

The script detects the current platform by default. Pass a supported VS Code
target such as `--target win32-x64`, `--skip-install` to reuse the currently
installed npm dependencies, or `--publish` to publish the generated VSIX after
packaging it. Cross-platform targets require the corresponding Rust target and
linker to be installed.

For a local prerelease package, pass a SemVer prerelease without changing the
tracked workspace or extension version. The script stages rewritten manifest
metadata in a temporary directory, does not publish the package, and writes the
VSIX to `dist/` as usual:

```console
rils run tools/rils-scripts -- release-vscode --allow-dirty --skip-install --preview-version 0.5.0-preview.0
```

Use a numeric preview suffix when publishing several local builds so VS Code can
distinguish their versions.
The build step bundles the extension and language client into `out/extension.js`, so packaged
VSIX files do not include the development `node_modules` tree.

From the repository root:

```sh
cargo build -p rils_analyzer
cd editors/vscode-rils
npm install
npm run check
```

Open `editors/vscode-rils` as a VS Code workspace and press `F5`. The included
launch configuration starts an Extension Development Host. The extension uses
`rils.server.path` when configured, then the Analyzer bundled in the VSIX so the
extension and server stay on the same release. Development extensions without a
bundled server fall back to the `rils-up` managed Analyzer under `RILS_HOME/bin`
(or `.rils/bin` in the user home). During repository development it can select the newest Analyzer build
from the workspace's `target/release` and `target/debug` directories, and finally
falls back to `rils-analyzer` on `PATH`. Reload the editor after changing the
active `rils-up` toolchain so the LSP process starts with the new version. The
Analyzer starts in the first workspace folder, allowing its `.rils-version` to
select the project toolchain; use `rils.server.path` when a multi-root workspace
needs a different explicit Analyzer.

For another analyzer location, set `rils.server.path`.

## Architecture

The extension is implemented in TypeScript and owns VS Code integration, language-client lifecycle, manifest
watching, and TextMate grammar files. Its bundled entry point is built from `src/extension.ts`.
Parsing and semantic analysis stay in the Rils Rust crate, while the
editor-neutral protocol implementation lives in `tools/rils-analyzer`. This
keeps the analyzer reusable by a future Rider plugin or another editor.
