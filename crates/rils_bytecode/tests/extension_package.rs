use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use rils_bytecode::{BytecodeHost, HostContract, compile_file};
use rils_frontend::{
    FunctionSignature,
    types::{IntegerType, Type},
};
use rils_project::{PROJECT_FILE_NAME, Project};

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn from_fixture(name: &str) -> Self {
        let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "rils_ext_pkg_{}_{}_{}",
            std::process::id(),
            id,
            name
        ));
        let _ = fs::remove_dir_all(&root);
        let src = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name);
        copy_dir(&src, &root);
        Self(root)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn copy_dir(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).unwrap();
    for entry in fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let ty = entry.file_type().unwrap();
        let target = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir(&entry.path(), &target);
        } else if ty.is_file() {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[test]
fn extension_package_manifest_compiles_via_dependency_and_keeps_capability_gated() {
    let temp = TempDir::from_fixture("extension_package");
    let manifest_dir = temp.0.join("packages/ext_calc/manifest");
    fs::create_dir_all(&manifest_dir).unwrap();

    let mut contract = HostContract::new();
    contract
        .register_function(
            1,
            "ext_calc_native::add_raw",
            FunctionSignature::fixed(
                vec![
                    Type::Integer(IntegerType::I32),
                    Type::Integer(IntegerType::I32),
                ],
                Type::Integer(IntegerType::I32),
            ),
            "ext::calc",
        )
        .unwrap();
    let manifest_path = manifest_dir.join("ext_calc.rilshm");
    fs::write(&manifest_path, contract.to_manifest_bytes().unwrap()).unwrap();

    let project = Project::from_file(temp.0.join(PROJECT_FILE_NAME)).unwrap();
    assert_eq!(project.host_manifests().len(), 1);
    assert_eq!(project.required_capabilities(), ["ext::calc"]);

    let module = compile_file(temp.0.join("src/main.rils")).unwrap();

    // Declaring `[host].capabilities` in `rils.toml` MUST NOT auto-grant runtime permission.
    let mut denied_host = BytecodeHost::standard();
    denied_host.register_host_contract(&contract).unwrap();
    denied_host
        .register_typed("ext_calc_native::add_raw", "ext::calc", |a: i32, b: i32| {
            a + b
        })
        .unwrap();
    let error = module.execute_with_host(&denied_host).unwrap_err();
    assert!(
        error.to_string().contains("ext::calc"),
        "expected capability denial mentioning `ext::calc`, got `{error}`"
    );

    // Explicitly granting the capability permits execution.
    let mut allowed_host = BytecodeHost::standard();
    allowed_host.register_host_contract(&contract).unwrap();
    allowed_host.allow_capability("ext::calc");
    allowed_host
        .register_typed("ext_calc_native::add_raw", "ext::calc", |a: i32, b: i32| {
            a + b
        })
        .unwrap();
    let value = module.execute_with_host(&allowed_host).unwrap();
    assert_eq!(value.to_string(), "42");
}
