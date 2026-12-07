# rils-analyzer

`rils-analyzer` is Rils's editor-independent Language Server Protocol (LSP)
implementation. The VS Code extension in `editors/vscode-rils` is its first
client; other editors can reuse the same executable.

## Build

```sh
cargo build -p rils_analyzer
```

The executable is written to `target/debug/rils-analyzer` (or
`target/debug/rils-analyzer.exe` on Windows).

## Current features

- syntax and semantic diagnostics
- go to definition and find references across the current document and indexed workspace modules
- hover information
- document symbols and ranked workspace symbol search (`workspace/symbol`)
- semantic cross-file rename (`textDocument/prepareRename` and `textDocument/rename`), including user trait method families and shorthand record-pattern expansion
- semantic tokens
- custom-type references inside annotations
- generic type aliases, trait associated types and fully qualified projections
- UFCS method symbols with go-to-definition for `Trait::method` and `<Type as Trait>::method`
- tuple fields, fixed arrays, `Vec<T>`, nested place borrowing and concrete index-expression analysis
- `rils.toml` project discovery and `src` workspace indexing with cross-file locations
- built-in standard-library metadata (`core`, `std`, and `prelude`) and synthesized `rils-stdlib:/` virtual documents embedded directly from `rils_builtins`; malformed workspace loads are reported without terminating the LSP process
- module declarations, imports, visibility symbols, and namespace semantic tokens
- verified `.rilshm` Host Manifest loading through the LSP `initializationOptions.hostManifestProjects` (and single-project `hostManifestPaths`)
- recursive `.rils/manifest` discovery and deterministic multi-fragment contract merging
- host module/member completion after `::`, including `use ... as ...` module aliases, signatures, and capabilities
- host enum and variant hover, including underlying integer types, raw values, and `BitFlags` metadata
- host enum variant, user `Type::` inherent associated item, and local trait method completion
- project module and public-item completion after `crate::`, `self::`, `super::`, or a `use` alias

Host manifests are binary runtime contracts. Each configured file is verified before its symbols are added to
diagnostics, type inference, hover, semantic tokens, and completion. Multiple manifests must use the same host ABI
and contract version and cannot contain conflicting declarations.

- inferred return, local binding, and pattern binding type hints
- complete higher-order function signatures such as `fn() -> fn() -> i32`

Code actions and richer module-aware refactorings remain future work.
