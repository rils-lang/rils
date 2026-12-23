use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

use rils_bytecode::{BytecodeModule, compile_file, compile_library};
use rils_runtime::Engine;

struct TempDir {
    root: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "rils-explicit-mod-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Self { root }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn eval_all_backends(entry: &std::path::Path) -> i32 {
    let interpreted = Engine::new()
        .eval_file_value(entry)
        .unwrap_or_else(|e| panic!("interpreter failed on {}: {e}", entry.display()))
        .get_cloned::<i32>()
        .unwrap();
    let module = compile_file(entry)
        .unwrap_or_else(|e| panic!("compile_file failed on {}: {e}", entry.display()));
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    for image in [&module, &loaded] {
        let actual = image.execute_value().unwrap().get_cloned::<i32>().unwrap();
        assert_eq!(
            actual,
            interpreted,
            "backend mismatch on {}",
            entry.display()
        );
    }
    interpreted
}

fn build_color_and_app_workspace(tag: &str) -> TempDir {
    let ws = TempDir::new(tag);
    let color = ws.root.join("color");
    let app = ws.root.join("app");
    fs::create_dir_all(color.join("src")).unwrap();
    fs::create_dir_all(app.join("src/sub")).unwrap();

    fs::write(
        color.join("rils.toml"),
        "[project]\nname = \"color\"\nsrc = \"src\"\n",
    )
    .unwrap();
    // Private module + pub use facade + pub mod + pub(crate) internal + dual-target main.rils.
    fs::write(
        color.join("src/lib.rils"),
        r#"
mod internal;
pub(crate) mod secret;
pub mod gradient;

pub use crate::internal::{Rgba8, parse_color};

pub fn version() -> i32 {
    10
}
"#,
    )
    .unwrap();
    fs::write(
        color.join("src/internal.rils"),
        r#"
pub struct Rgba8 {
    pub r: i32,
    pub g: i32,
    pub b: i32,
}

pub fn parse_color(v: i32) -> Rgba8 {
    Rgba8 {
        r: v + crate::version(),
        g: crate::secret::bias(),
        b: 2,
    }
}
"#,
    )
    .unwrap();
    fs::write(
        color.join("src/secret.rils"),
        "pub(crate) fn bias() -> i32 { 3 }\n",
    )
    .unwrap();
    fs::write(
        color.join("src/gradient.rils"),
        r#"
use super::internal::{Rgba8, parse_color};

pub fn mix(seed: i32) -> i32 {
    let c: Rgba8 = parse_color(seed);
    c.r + c.g + c.b + crate::secret::bias()
}
"#,
    )
    .unwrap();
    // Dual-target binary entry inside `color` referencing its own library via `color::...`.
    fs::write(
        color.join("src/main.rils"),
        r#"
use color::{parse_color, version};

pub fn demo_only_in_main() -> i32 {
    999
}

fn main() -> i32 {
    let c = parse_color(5);
    c.r + c.g + c.b + version() + color::gradient::mix(1)
}
"#,
    )
    .unwrap();
    // Unlinked broken file inside `color/src` must be completely ignored!
    fs::write(
        color.join("src/unlinked_broken.rils"),
        "this is @@@ not valid syntax",
    )
    .unwrap();

    fs::write(
        app.join("rils.toml"),
        "[project]\nname = \"app\"\nsrc = \"src\"\n\n[dependencies]\ncolor = { path = \"../color\" }\n",
    )
    .unwrap();
    fs::write(
        app.join("src/sub.rils"),
        r#"
pub mod deep;

pub fn from_sub() -> i32 {
    color::gradient::mix(2) + self::deep::from_deep()
}
"#,
    )
    .unwrap();
    fs::write(
        app.join("src/sub/deep.rils"),
        r#"
use color::parse_color;

pub fn from_deep() -> i32 {
    let c = parse_color(4);
    c.r + c.g + c.b
}
"#,
    )
    .unwrap();
    fs::write(
        app.join("src/main.rils"),
        r#"
mod sub;

use color::{Rgba8, parse_color};
use color as palette;

fn main() -> i32 {
    let a: Rgba8 = parse_color(1);
    let b = palette::version();
    a.r + a.g + a.b + b + crate::sub::from_sub()
}
"#,
    )
    .unwrap();
    // Unlinked broken file inside `app/src` must also be ignored!
    fs::write(app.join("src/orphan_syntax_error.rils"), "fn broken( { @@@").unwrap();

    ws
}

#[test]
fn external_packages_isolated_crate_roots_and_dual_target_agree_across_backends() {
    let ws = build_color_and_app_workspace("happy");

    // 1. Standalone dual-target `color/src/main.rils` imports its own `lib.rils` via `color::`.
    // c = parse_color(5) -> (15, 3, 2) => 20; version = 10; mix(1) = (11+3+2)+3 = 19 => 49.
    assert_eq!(eval_all_backends(&ws.root.join("color/src/main.rils")), 49);

    // 2. `compile_library` on dual-target `color` bundles ONLY `lib.rils` (no `main`, no `lib::`).
    let lib = compile_library(ws.root.join("color")).unwrap();
    assert_eq!(
        lib.module()
            .call_value("version", vec![])
            .unwrap()
            .get_cloned::<i32>(),
        Ok(10)
    );
    assert_eq!(
        lib.module()
            .call_value(
                "gradient::mix",
                vec![rils_execution::value::native_i32(2).into()]
            )
            .unwrap()
            .get_cloned::<i32>(),
        Ok(20)
    );
    assert!(
        lib.module()
            .call_value("demo_only_in_main", vec![])
            .is_err()
    );
    assert!(
        lib.module()
            .call_value("main::demo_only_in_main", vec![])
            .is_err()
    );
    assert!(lib.module().call_value("lib::version", vec![]).is_err());

    // 3. Consumer `app/src/main.rils` uses `color::...` directly from root and nested `sub/deep.rils`.
    // a = parse_color(1) -> (11,3,2) => 16; b = 10; mix(2) = (12+3+2)+3 = 20; from_deep() = (14+3+2) = 19 => 65.
    assert_eq!(eval_all_backends(&ws.root.join("app/src/main.rils")), 65);
}

#[test]
fn package_root_boundaries_and_private_module_encapsulation_are_enforced() {
    let ws = build_color_and_app_workspace("boundaries");
    let app_main = ws.root.join("app/src/main.rils");

    let cases: &[(&str, &str)] = &[
        (
            "use crate::color::parse_color;\nfn main() -> i32 { parse_color(1).r }\n",
            "external package `color` cannot be referenced via `crate::color`",
        ),
        (
            "fn main() -> i32 { crate::color::version() }\n",
            "external package `color` cannot be referenced via `crate::color`",
        ),
        (
            "use color::internal::parse_color;\nfn main() -> i32 { parse_color(1).r }\n",
            "private",
        ),
        ("fn main() -> i32 { color::secret::bias() }\n", "private"),
        (
            "fn main() -> i32 { color::main::demo_only_in_main() }\n",
            "color::main",
        ),
        ("fn main() -> i32 { color::lib::version() }\n", "color::lib"),
        (
            "mod color;\nfn main() -> i32 { 0 }\n",
            "conflicts with dependency package `color`",
        ),
    ];

    for (source, expected) in cases {
        fs::write(&app_main, source).unwrap();
        let interp_err = Engine::new()
            .eval_file_value(&app_main)
            .expect_err(&format!("interpreter accepted invalid case:\n{source}"))
            .to_string();
        let compile_err = compile_file(&app_main)
            .err()
            .unwrap_or_else(|| panic!("compiler accepted invalid case:\n{source}"))
            .to_string();
        assert!(
            interp_err.contains(expected),
            "interpreter expected `{expected}` for:\n{source}\ngot:\n{interp_err}"
        );
        assert!(
            compile_err.contains(expected),
            "compiler expected `{expected}` for:\n{source}\ngot:\n{compile_err}"
        );
    }

    // `super::` inside dependency `lib.rils` cannot escape the dependency's package root.
    let color_lib = ws.root.join("color/src/lib.rils");
    fs::write(&app_main, "fn main() -> i32 { color::escape() }\n").unwrap();
    fs::write(&color_lib, "pub fn escape() -> i32 { super::main() }\n").unwrap();
    assert!(Engine::new().eval_file_value(&app_main).is_err());
    assert!(compile_file(&app_main).is_err());
}

#[test]
fn rust_2018_nested_mod_lookup_and_error_cases_agree_in_all_backends() {
    let ws = TempDir::new("nested");
    fs::create_dir_all(ws.root.join("src/file_mod")).unwrap();
    fs::create_dir_all(ws.root.join("src/dir_mod")).unwrap();
    fs::create_dir_all(ws.root.join("src/inline_dir")).unwrap();
    fs::write(
        ws.root.join("rils.toml"),
        "[project]\nname = \"nested\"\nsrc = \"src\"\n",
    )
    .unwrap();
    fs::write(ws.root.join("src/file_mod.rils"), "pub mod child;\n").unwrap();
    fs::write(
        ws.root.join("src/file_mod/child.rils"),
        "pub fn a() -> i32 { 10 }\n",
    )
    .unwrap();
    fs::write(ws.root.join("src/dir_mod/mod.rils"), "pub mod leaf;\n").unwrap();
    fs::write(
        ws.root.join("src/dir_mod/leaf.rils"),
        "pub fn b() -> i32 { 20 }\n",
    )
    .unwrap();
    fs::write(
        ws.root.join("src/inline_dir/nested_child.rils"),
        "pub fn c() -> i32 { 12 }\n",
    )
    .unwrap();
    let entry = ws.root.join("src/main.rils");
    fs::write(
        &entry,
        r#"
mod file_mod;
mod dir_mod;
mod inline_dir {
    pub mod nested_child;
}

fn main() -> i32 {
    crate::file_mod::child::a() + crate::dir_mod::leaf::b() + crate::inline_dir::nested_child::c()
}
"#,
    )
    .unwrap();

    assert_eq!(eval_all_backends(&entry), 42);

    // Missing module declaration error.
    fs::write(&entry, "mod does_not_exist;\nfn main() -> i32 { 0 }\n").unwrap();
    for err in [
        Engine::new()
            .eval_file_value(&entry)
            .unwrap_err()
            .to_string(),
        compile_file(&entry).err().unwrap().to_string(),
    ] {
        assert!(err.contains("cannot find module `does_not_exist`"), "{err}");
    }

    // Ambiguous module error (both `ambig.rils` and `ambig/mod.rils`).
    fs::create_dir_all(ws.root.join("src/ambig")).unwrap();
    fs::write(ws.root.join("src/ambig.rils"), "pub fn x() -> i32 { 1 }\n").unwrap();
    fs::write(
        ws.root.join("src/ambig/mod.rils"),
        "pub fn x() -> i32 { 2 }\n",
    )
    .unwrap();
    fs::write(&entry, "mod ambig;\nfn main() -> i32 { 0 }\n").unwrap();
    for err in [
        Engine::new()
            .eval_file_value(&entry)
            .unwrap_err()
            .to_string(),
        compile_file(&entry).err().unwrap().to_string(),
    ] {
        assert!(err.contains("provided by both"), "{err}");
    }
}

#[test]
fn reexported_types_allow_associated_functions_and_variants_across_private_modules() {
    let ws = TempDir::new("facade-types");
    let color = ws.root.join("color");
    let app = ws.root.join("app");
    fs::create_dir_all(color.join("src")).unwrap();
    fs::create_dir_all(app.join("src")).unwrap();

    fs::write(
        color.join("rils.toml"),
        "[project]\nname = \"color\"\nsrc = \"src\"\n",
    )
    .unwrap();
    fs::write(
        color.join("src/lib.rils"),
        r#"
mod internal;

pub use crate::internal::{Alpha, Rgba8, Space, Srgb, Tag, space_code};
"#,
    )
    .unwrap();
    fs::write(color.join("src/prelude.rils"), "pub use crate::Rgba8;\n").unwrap();
    fs::write(
        color.join("src/internal.rils"),
        r#"
pub struct Rgba8 {
    pub r: i32,
    pub g: i32,
    pub b: i32,
}

impl Rgba8 {
    pub fn from_rgb(r: i32, g: i32, b: i32) -> Self {
        Rgba8 { r: r, g: g, b: b }
    }

    fn secret_ctor() -> Self {
        Rgba8 { r: 99, g: 99, b: 99 }
    }
}

pub trait Space {
    fn id() -> i32;
}

pub struct Srgb {}

impl Space for Srgb {
    fn id() -> i32 {
        7
    }
}

pub struct Alpha<CS> {
    pub value: i32,
}

impl<CS> Alpha<CS> {
    pub fn from_value(value: i32) -> Self {
        Alpha { value: value }
    }
}

// Parameter `color` intentionally shadows the package name `color` while calling `CS::id()`.
pub fn space_code<CS: Space>(color: Alpha<CS>) -> i32 {
    color.value + CS::id()
}

pub enum Tag {
    Srgb,
    Oklch,
}

impl Tag {
    pub fn code(&self) -> i32 {
        match self {
            Tag::Srgb => 1,
            Tag::Oklch => 2,
        }
    }
}
"#,
    )
    .unwrap();
    fs::write(
        color.join("src/main.rils"),
        r#"
use color::{Alpha, Rgba8, Srgb, Tag, space_code};

fn main() -> i32 {
    let a = Rgba8::from_rgb(1, 2, 3);
    let b = color::Rgba8::from_rgb(4, 5, 6);
    let g = Alpha::<Srgb>::from_value(5);
    a.r + a.g + a.b + b.r + b.g + b.b + space_code(g) + Tag::Oklch.code()
}
"#,
    )
    .unwrap();

    fs::write(
        app.join("rils.toml"),
        "[project]\nname = \"app\"\nsrc = \"src\"\n\n[dependencies]\ncolor = { path = \"../color\", prelude = true }\n",
    )
    .unwrap();
    fs::write(
        app.join("src/sub.rils"),
        r#"
// Uses `Rgba8` solely through `color/src/prelude.rils` from inside a submodule.
pub fn via_prelude() -> i32 {
    let c: Rgba8 = Rgba8::from_rgb(10, 20, 30);
    c.r + c.g + c.b
}
"#,
    )
    .unwrap();
    let app_main = app.join("src/main.rils");
    fs::write(
        &app_main,
        r#"
mod sub;

use color::{Alpha, Srgb, Tag, space_code};

fn main() -> i32 {
    let a = Rgba8::from_rgb(1, 2, 3);
    let b = color::Rgba8::from_rgb(4, 5, 6);
    let g = Alpha::<Srgb>::from_value(5);
    let t = match color::Tag::Srgb {
        Tag::Srgb => 7,
        Tag::Oklch => 0,
    };
    a.r + a.g + a.b + b.r + b.g + b.b + space_code(g) + t + crate::sub::via_prelude()
}
"#,
    )
    .unwrap();

    // Dual-target `color/src/main.rils`: (1+2+3) + (4+5+6) + (5+7) + 2 = 35.
    assert_eq!(eval_all_backends(&color.join("src/main.rils")), 35);
    // Consumer `app/src/main.rils`: (1+2+3) + (4+5+6) + (5+7) + 7 + (10+20+30) = 100.
    assert_eq!(eval_all_backends(&app_main), 100);

    // Negative boundaries must still be rejected in both backends.
    let rejected: &[(&str, &str)] = &[
        (
            "fn main() -> i32 { color::internal::Rgba8::from_rgb(1, 2, 3).r }\n",
            "private",
        ),
        ("fn main() -> i32 { Rgba8::secret_ctor().r }\n", "private"),
        (
            "pub mod leak { use color::Tag; }\nfn main() -> i32 { leak::Tag::Srgb.code() }\n",
            "private",
        ),
    ];
    for (source, expected) in rejected {
        fs::write(&app_main, source).unwrap();
        let interp_err = Engine::new()
            .eval_file_value(&app_main)
            .expect_err(&format!("interpreter accepted invalid case:\n{source}"))
            .to_string();
        let compile_err = compile_file(&app_main)
            .err()
            .unwrap_or_else(|| panic!("compiler accepted invalid case:\n{source}"))
            .to_string();
        assert!(
            interp_err.contains(expected),
            "interpreter expected `{expected}` for:\n{source}\ngot:\n{interp_err}"
        );
        assert!(
            compile_err.contains(expected),
            "compiler expected `{expected}` for:\n{source}\ngot:\n{compile_err}"
        );
    }
}

#[test]
fn dual_target_lib_can_use_project_dependencies_and_bin_imports_own_lib() {
    let ws = TempDir::new("dual-target-dep");
    let color = ws.root.join("color");
    let app = ws.root.join("app");
    fs::create_dir_all(color.join("src")).unwrap();
    fs::create_dir_all(app.join("src")).unwrap();

    fs::write(
        color.join("rils.toml"),
        "[project]\nname = \"color\"\nsrc = \"src\"\n",
    )
    .unwrap();
    fs::write(
        color.join("src/lib.rils"),
        "pub mod palette;\nmod rgba8;\npub use crate::rgba8::Rgba8;\n",
    )
    .unwrap();
    fs::write(
        color.join("src/rgba8.rils"),
        "pub struct Rgba8 { pub r: i32, pub g: i32, pub b: i32 }\n",
    )
    .unwrap();
    fs::write(
        color.join("src/palette.rils"),
        "use super::rgba8::Rgba8;\npub fn crimson() -> Rgba8 { Rgba8 { r: 220, g: 20, b: 60 } }\n",
    )
    .unwrap();

    fs::write(
        app.join("rils.toml"),
        "[project]\nname = \"app\"\nsrc = \"src\"\n\n[dependencies]\ncolor = { path = \"../color\" }\n",
    )
    .unwrap();
    fs::write(
        app.join("src/lib.rils"),
        r#"
use color::{Rgba8, palette};

pub fn sum_crimson() -> i32 {
    let rgb: Rgba8 = palette::crimson();
    rgb.r + rgb.g + rgb.b
}
"#,
    )
    .unwrap();
    let app_main = app.join("src/main.rils");
    fs::write(
        &app_main,
        r#"
use app::*;

fn main() -> i32 {
    sum_crimson()
}
"#,
    )
    .unwrap();

    // 220 + 20 + 60 = 300 across interpreter, VM, and reloaded `.rilsbc`.
    assert_eq!(eval_all_backends(&app_main), 300);

    // `crate::color` inside dual-target `lib.rils` is still rejected with the migration diagnostic.
    fs::write(
        app.join("src/lib.rils"),
        "use crate::color::palette;\npub fn sum_crimson() -> i32 { palette::crimson().r }\n",
    )
    .unwrap();
    for err in [
        Engine::new()
            .eval_file_value(&app_main)
            .unwrap_err()
            .to_string(),
        compile_file(&app_main).err().unwrap().to_string(),
    ] {
        assert!(
            err.contains("external package `color` cannot be referenced via `crate::color`"),
            "{err}"
        );
    }
}
