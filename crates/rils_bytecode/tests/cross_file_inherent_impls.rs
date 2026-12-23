use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

use rils_bytecode::{BytecodeModule, compile_file};

struct TempProject {
    root: PathBuf,
}

impl TempProject {
    fn from_fixture(name: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "rils-cross-impl-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name);
        copy_dir_all(&fixture, &root);
        Self { root }
    }
}

impl Drop for TempProject {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn copy_dir_all(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).unwrap();
    for entry in fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let ty = entry.file_type().unwrap();
        let target = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_all(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[test]
fn cross_file_inherent_methods_and_associated_functions_agree_across_backends() {
    let entry = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/cross_file_inherent_impls/src/main.rils");

    // Expected:
    // c = 6 -> s1 = 19, s2 = 19, s3 = 19 (57)
    // c3 = 3
    // merged = 6 + 5 = 11 -> tag_bonus = 11
    // made = 2
    // box_sum = 10 + 10 + 10 + 20 = 50
    // tok = 7
    // total = 57 + 3 + 11 + 2 + 50 + 7 = 130
    let interpreted = rils_runtime::Engine::new()
        .eval_file_value(&entry)
        .expect("interpreter cross-file inherent impls");
    let compiled = compile_file(&entry).expect("bytecode compile cross-file inherent impls");
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();

    for (backend, value) in [
        ("interpreter", interpreted),
        ("vm", compiled.execute_value().unwrap()),
        ("loaded vm", loaded.execute_value().unwrap()),
    ] {
        assert_eq!(value.get_cloned::<i32>(), Ok(130), "{backend}");
    }
}

#[test]
fn cross_file_inherent_methods_enforce_bounds_mutability_and_moves_in_all_backends() {
    let cases = [
        (
            "mod models;\nuse crate::models::Boxed;\nlet b = Boxed::new(\"hi\".to_string());\nlet _ = b.dup();\n0\n",
            "Copy",
        ),
        (
            "mod models;\nuse crate::models::Boxed;\nlet b = Boxed::new(\"hi\".to_string());\nlet _ = Boxed::dup(&b);\n0\n",
            "Copy",
        ),
        (
            "mod models;\nuse crate::models::Counter;\nlet c = Counter::new(1);\nc.bump(2);\n0\n",
            "immutable",
        ),
        (
            "mod models;\nuse crate::models::Counter;\nlet c = Counter::new(1);\nlet _ = c.into_value();\nc.score()\n",
            "moved",
        ),
    ];

    for (source, expected) in cases {
        let ws = TempProject::from_fixture("cross_file_inherent_impls");
        let entry = ws.root.join("src/main.rils");
        fs::write(&entry, source).unwrap();

        let interp_err = rils_runtime::Engine::new()
            .eval_file_value(&entry)
            .expect_err(&format!("interpreter accepted invalid case:\n{source}"))
            .to_string();
        let compile_err = compile_file(&entry)
            .err()
            .unwrap_or_else(|| panic!("compiler accepted invalid case:\n{source}"))
            .to_string();

        assert!(
            interp_err.contains(expected),
            "interpreter mismatch for `{expected}`:\n{interp_err}\n{source}"
        );
        assert!(
            compile_err.contains(expected),
            "compiler mismatch for `{expected}`:\n{compile_err}\n{source}"
        );
    }
}
