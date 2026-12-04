# rils_host_macros

Optional procedural derive macros for mapping custom Rust `struct` types directly to Rils bytecode
linear VM slots without `Value` boxing:

- `#[derive(RilsType)]` — implements `RilsType` (`Type::Named { name, arguments }`)
- `#[derive(IntoRilsSlot)]` — writes Rust struct fields directly into a Rils record slot by field name with reverse-drop cleanup on partial error
- `#[derive(FromRilsSlot)]` — consumes a Rils record slot into a Rust struct by field name with remaining-field drop cleanup on partial error
- `#[derive(FromRilsRef)]` — reads a borrowed `&Struct` (`RefArg<Struct>`) without moving or dropping the VM slot

## Attributes

- Container:
  - `#[rils(name = "geom::Point")]` — override the Rils type name (defaults to the Rust struct identifier)
  - `#[rils(crate = ::rils_bytecode)]` or `#[rils(crate = "::rils_bytecode")]` — override the crate path exporting `RilsType` / `IntoRilsSlot` / `FromRilsSlot` / `FromRilsRef` / `Type` / `LayoutId` / `RawVmContext` (defaults to `::rils`)
- Field:
  - `#[rils(rename = "type")]` — override the Rils field name (defaults to the Rust field identifier)

## Example

```rust,ignore
use rils_host_macros::{FromRilsRef, FromRilsSlot, IntoRilsSlot, RilsType};

#[derive(Debug, PartialEq, RilsType, IntoRilsSlot, FromRilsSlot, FromRilsRef)]
struct Point {
    x: i32,
    y: i32,
}
```
