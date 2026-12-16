use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

use rils_bytecode::{
    BytecodeHost, HostContract, IncrementalCacheStatus, IncrementalCompiler, RilsLibrary,
    compile_file, compile_file_cached, compile_library, compile_library_cached,
};
use rils_frontend::types::{FunctionSignature, IntegerType, Type};

struct TempWorkspace {
    root: PathBuf,
}

impl TempWorkspace {
    fn from_fixture(name: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "rils-incremental-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name);
        copy_dir_all(&fixture, &root);
        Self { root }
    }

    fn empty() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "rils-incremental-empty-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&root).unwrap();
        Self { root }
    }
}

impl Drop for TempWorkspace {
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

fn eval_i32(module: &rils_bytecode::BytecodeModule) -> i32 {
    let val = module.execute().expect("execute compiled bytecode");
    val.to_string().parse::<i32>().expect("i32 result")
}

#[test]
fn incremental_project_build_hits_tier1_and_tier2_caches_with_full_parity() {
    let ws = TempWorkspace::from_fixture("incremental_project");
    let entry = ws.root.join("src/main.rils");
    let cache_dir = ws.root.join(".rils-cache");

    // Expected initial value:
    // Counter::new(4).score() = 4*3 + 1 = 13
    // Counter::new(4).bumped(5) = 4 + 5 = 9
    // combine(2, 10) = scale(2) + 10 = (2*3 + 2) + 10 = 18
    // apply_scale(3, scale) = 3*3 + 2 = 11
    // sum = 13 + 9 + 18 + 11 = 51
    let cold = compile_file(&entry).unwrap();
    assert_eq!(eval_i32(&cold), 51);

    let mut compiler = IncrementalCompiler::with_cache_dir(&cache_dir);
    let first = compiler.compile_file(&entry).unwrap();
    assert_eq!(
        first.stats.status,
        Some(IncrementalCacheStatus::FullRebuild)
    );
    assert_eq!(first.stats.reused_functions, 0);
    assert!(first.stats.recompiled_functions >= 6);
    assert_eq!(first.module.function_count(), cold.function_count());
    assert_eq!(first.module.instruction_count(), cold.instruction_count());
    assert_eq!(eval_i32(&first.module), 51);

    // Tier 1 in-memory artifact hit.
    let second = compiler.compile_file(&entry).unwrap();
    assert_eq!(
        second.stats.status,
        Some(IncrementalCacheStatus::ArtifactHit)
    );
    assert_eq!(second.stats.reparsed_files, 0);
    assert_eq!(eval_i32(&second.module), 51);

    // Tier 1 persistent disk hit from a fresh IncrementalCompiler instance.
    let disk_hit = compile_file_cached(&entry, &cache_dir).unwrap();
    assert_eq!(
        disk_hit.stats.status,
        Some(IncrementalCacheStatus::ArtifactHit)
    );
    assert_eq!(eval_i32(&disk_hit.module), 51);

    // Tier 2: edit ONLY one free function body in src/math.rils (keep signature identical).
    let math_path = ws.root.join("src/math.rils");
    fs::write(
        &math_path,
        "use crate::models::FACTOR;\n\npub fn scale(x: i32) -> i32 {\n    x * FACTOR + 100\n}\n\npub fn combine(a: i32, b: i32) -> i32 {\n    scale(a) + b\n}\n",
    )
    .unwrap();
    let after_free_edit = compiler.compile_file(&entry).unwrap();
    assert_eq!(
        after_free_edit.stats.status,
        Some(IncrementalCacheStatus::IncrementalHit)
    );
    assert_eq!(after_free_edit.stats.reparsed_files, 1);
    assert!(
        after_free_edit.stats.reused_functions >= 5,
        "expected unchanged functions across other modules to be reused, got {:?}",
        after_free_edit.stats
    );
    let cold_after_free = compile_file(&entry).unwrap();
    assert_eq!(
        eval_i32(&after_free_edit.module),
        eval_i32(&cold_after_free)
    );
    assert_eq!(eval_i32(&after_free_edit.module), 51 + 98 + 98);

    // Tier 2: edit ONLY one impl method body in src/models.rils.
    let models_path = ws.root.join("src/models.rils");
    let models_src = fs::read_to_string(&models_path).unwrap();
    fs::write(
        &models_path,
        models_src.replace("self.value * FACTOR + 1", "self.value * FACTOR + 50"),
    )
    .unwrap();
    let after_impl_edit = compiler.compile_file(&entry).unwrap();
    assert_eq!(
        after_impl_edit.stats.status,
        Some(IncrementalCacheStatus::IncrementalHit)
    );
    assert_eq!(after_impl_edit.stats.reparsed_files, 1);
    assert!(
        after_impl_edit.stats.reused_functions >= 4,
        "expected unchanged functions in math/helpers/main to be reused, got {:?}",
        after_impl_edit.stats
    );
    let cold_after_impl = compile_file(&entry).unwrap();
    assert_eq!(
        eval_i32(&after_impl_edit.module),
        eval_i32(&cold_after_impl)
    );
    assert_eq!(eval_i32(&after_impl_edit.module), 51 + 98 + 98 + 49);
}

#[test]
fn incremental_invalidation_handles_consts_generics_signatures_topology_and_corruption() {
    let ws = TempWorkspace::from_fixture("incremental_project");
    let entry = ws.root.join("src/main.rils");
    let cache_dir = ws.root.join(".rils-cache");
    let mut compiler = IncrementalCompiler::with_cache_dir(&cache_dir);

    assert_eq!(eval_i32(&compiler.compile_file(&entry).unwrap().module), 51);

    // 1. Changing a `pub const` invalidates all dependent functions.
    let models_path = ws.root.join("src/models.rils");
    let models_orig = fs::read_to_string(&models_path).unwrap();
    fs::write(
        &models_path,
        models_orig.replace("pub const FACTOR: i32 = 3;", "pub const FACTOR: i32 = 10;"),
    )
    .unwrap();
    let const_out = compiler.compile_file(&entry).unwrap();
    let cold_const = compile_file(&entry).unwrap();
    assert_eq!(eval_i32(&const_out.module), eval_i32(&cold_const));
    assert_ne!(eval_i32(&const_out.module), 51);

    // 2. Changing a generic template body updates instantiated code (even while callers replay).
    let models_cur = fs::read_to_string(&models_path).unwrap();
    let models_norm = models_cur.replace("\r\n", "\n");
    fs::write(
        &models_path,
        models_norm.replace(
            "pub fn wrap_pair<T: Copy>(x: T, fallback: T) -> (T, T) {\n    (x, fallback)\n}",
            "pub fn wrap_pair<T: Copy>(x: T, fallback: T) -> (T, T) {\n    (fallback, x)\n}",
        ),
    )
    .unwrap();
    let generic_out = compiler.compile_file(&entry).unwrap();
    let cold_generic = compile_file(&entry).unwrap();
    assert_eq!(eval_i32(&generic_out.module), eval_i32(&cold_generic));
    assert_ne!(eval_i32(&generic_out.module), eval_i32(&cold_const));
    // Restore wrap_pair for subsequent assertions.
    fs::write(&models_path, &models_cur).unwrap();
    let restored_out = compiler.compile_file(&entry).unwrap();
    assert_eq!(eval_i32(&restored_out.module), eval_i32(&cold_const));

    // 3. Topology change: add a new module `src/extra.rils` and call it, then remove it.
    let extra_path = ws.root.join("src/extra.rils");
    fs::write(&extra_path, "pub fn bonus() -> i32 { 77 }\n").unwrap();
    let main_orig = fs::read_to_string(&entry).unwrap();
    fs::write(
        &entry,
        format!(
            "mod extra;\nuse crate::extra::bonus;\n{}",
            main_orig.replace("sum_vec(&xs)", "sum_vec(&xs) + bonus()")
        ),
    )
    .unwrap();
    let added_out = compiler.compile_file(&entry).unwrap();
    assert_eq!(eval_i32(&added_out.module), eval_i32(&cold_const) + 77);

    fs::remove_file(&extra_path).unwrap();
    fs::write(&entry, &main_orig).unwrap();
    let removed_out = compiler.compile_file(&entry).unwrap();
    assert_eq!(eval_i32(&removed_out.module), eval_i32(&cold_const));

    // 4. Corrupt the disk cache file and verify a fresh session recovers seamlessly.
    let artifacts_dir = cache_dir.join("artifacts");
    for file in fs::read_dir(&artifacts_dir).unwrap() {
        let path = file.unwrap().path();
        if path.extension().is_some_and(|e| e == "rilsbc") {
            fs::write(&path, b"CORRUPTED_BYTECODE_DATA").unwrap();
        }
    }
    let recovered = compile_file_cached(&entry, &cache_dir).unwrap();
    assert_ne!(
        recovered.stats.status,
        Some(IncrementalCacheStatus::ArtifactHit)
    );
    assert_eq!(eval_i32(&recovered.module), eval_i32(&cold_const));
    // Re-running now hits the repaired disk artifact cache.
    let repaired_hit = compile_file_cached(&entry, &cache_dir).unwrap();
    assert_eq!(
        repaired_hit.stats.status,
        Some(IncrementalCacheStatus::ArtifactHit)
    );

    // 5. Compile error followed by recovery leaves cache healthy.
    let math_path = ws.root.join("src/math.rils");
    let math_good = fs::read_to_string(&math_path).unwrap();
    fs::write(&math_path, "pub fn scale(x: i32) -> i32 { \"bad\" }\n").unwrap();
    assert!(compiler.compile_file(&entry).is_err());

    fs::write(&math_path, math_good).unwrap();
    let after_fix = compiler.compile_file(&entry).unwrap();
    assert_eq!(eval_i32(&after_fix.module), eval_i32(&cold_const));
}

#[test]
fn incremental_compilation_respects_host_contract_changes() {
    let ws = TempWorkspace::empty();
    let entry = ws.root.join("main.rils");
    let cache_dir = ws.root.join(".cache");
    fs::write(&entry, "game::tick()\n").unwrap();

    let mut contract_a = HostContract::new();
    contract_a
        .register_function(
            1,
            "game::tick",
            FunctionSignature::fixed(vec![], Type::Integer(IntegerType::I32)),
            "game.time",
        )
        .unwrap();

    let mut contract_b = HostContract::new();
    contract_b
        .register_function(
            2,
            "game::tick",
            FunctionSignature::fixed(vec![], Type::Integer(IntegerType::I64)),
            "game.time",
        )
        .unwrap();

    let mut compiler = IncrementalCompiler::with_cache_dir(&cache_dir);
    let out_a = compiler
        .compile_file_with_host(&entry, &contract_a)
        .unwrap();
    assert_eq!(
        out_a.stats.status,
        Some(IncrementalCacheStatus::FullRebuild)
    );

    let out_a_hit = compiler
        .compile_file_with_host(&entry, &contract_a)
        .unwrap();
    assert_eq!(
        out_a_hit.stats.status,
        Some(IncrementalCacheStatus::ArtifactHit)
    );

    // Different host contract MUST NOT hit contract_a's artifact cache.
    let out_b = compiler
        .compile_file_with_host(&entry, &contract_b)
        .unwrap();
    assert_ne!(
        out_b.stats.status,
        Some(IncrementalCacheStatus::ArtifactHit)
    );

    let mut host_b = BytecodeHost::standard();
    host_b.register_host_contract(&contract_b).unwrap();
    host_b.allow_capability("game.time");
    host_b
        .register_typed("game::tick", "game.time", || 999i64)
        .unwrap();
    let result = out_b.module.execute_with_host(&host_b).unwrap();
    assert_eq!(result.to_string(), "999");
}

#[test]
fn incremental_library_and_legacy_external_mod_builds_work() {
    // Library project incremental compilation.
    let lib_ws = TempWorkspace::from_fixture("incremental_lib");
    let lib_cache = lib_ws.root.join(".cache");
    let mut compiler = IncrementalCompiler::with_cache_dir(&lib_cache);

    let first_lib = compiler.compile_library(&lib_ws.root).unwrap();
    assert_eq!(
        first_lib.stats.status,
        Some(IncrementalCacheStatus::FullRebuild)
    );
    let cold_lib = compile_library(&lib_ws.root).unwrap();
    assert_eq!(
        first_lib.library.module().function_count(),
        cold_lib.module().function_count()
    );

    let second_lib = compiler.compile_library(&lib_ws.root).unwrap();
    assert_eq!(
        second_lib.stats.status,
        Some(IncrementalCacheStatus::ArtifactHit)
    );
    let disk_lib = compile_library_cached(&lib_ws.root, &lib_cache).unwrap();
    assert_eq!(
        disk_lib.stats.status,
        Some(IncrementalCacheStatus::ArtifactHit)
    );
    let roundtrip = RilsLibrary::from_bytes(&disk_lib.library.to_bytes().unwrap()).unwrap();
    assert_eq!(roundtrip.name(), "incremental_lib");

    // Edit base.rils body -> IncrementalHit.
    fs::write(
        lib_ws.root.join("src/base.rils"),
        "pub fn base_value() -> i32 { 25 }\n",
    )
    .unwrap();
    let edited_lib = compiler.compile_library(&lib_ws.root).unwrap();
    assert_eq!(
        edited_lib.stats.status,
        Some(IncrementalCacheStatus::IncrementalHit)
    );
    let mut inst = edited_lib
        .library
        .module()
        .link_standard()
        .unwrap()
        .instantiate()
        .unwrap();
    let compute = inst.typed_fn::<(i32,), i32>("api::compute").unwrap();
    assert_eq!(compute.call(&mut inst, (4,)).unwrap(), 33);

    // Legacy loose script with external `mod helper;`.
    let legacy = TempWorkspace::empty();
    let main_path = legacy.root.join("main.rils");
    let helper_path = legacy.root.join("helper.rils");
    let legacy_cache = legacy.root.join(".cache");
    fs::write(&helper_path, "pub fn answer() -> i32 { 40 }\n").unwrap();
    fs::write(&main_path, "mod helper;\nhelper::answer() + 2\n").unwrap();

    let first = compile_file_cached(&main_path, &legacy_cache).unwrap();
    assert_eq!(eval_i32(&first.module), 42);

    let hit = compile_file_cached(&main_path, &legacy_cache).unwrap();
    assert_eq!(hit.stats.status, Some(IncrementalCacheStatus::ArtifactHit));
    assert_eq!(eval_i32(&hit.module), 42);

    fs::write(&helper_path, "pub fn answer() -> i32 { 100 }\n").unwrap();
    let updated = compile_file_cached(&main_path, &legacy_cache).unwrap();
    assert_ne!(
        updated.stats.status,
        Some(IncrementalCacheStatus::ArtifactHit)
    );
    assert_eq!(eval_i32(&updated.module), 102);
}

#[test]
fn cold_process_disk_mir_cache_hits_and_recovers_from_corruption() {
    let ws = TempWorkspace::from_fixture("incremental_project");
    let entry = ws.root.join("src/main.rils");
    let cache_dir = ws.root.join(".rils-cache");

    // Process 1: cold compile populates both `artifacts/*.rilsbc` and `mir_units/*.rilsmir`.
    let first = compile_file_cached(&entry, &cache_dir).unwrap();
    assert_eq!(
        first.stats.status,
        Some(IncrementalCacheStatus::FullRebuild)
    );
    assert_eq!(eval_i32(&first.module), 51);

    let mir_dir = cache_dir.join("mir_units");
    let mir_files: Vec<_> = fs::read_dir(&mir_dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "rilsmir"))
        .collect();
    assert!(
        !mir_files.is_empty(),
        "expected persisted .rilsmir cache file"
    );

    // Edit 1 file so Tier 1 misses, then run a brand-new cold `compile_file_cached`.
    let math_path = ws.root.join("src/math.rils");
    fs::write(
        &math_path,
        "use crate::models::FACTOR;\n\npub fn scale(x: i32) -> i32 {\n    x * FACTOR + 40\n}\n\npub fn combine(a: i32, b: i32) -> i32 {\n    scale(a) + b\n}\n",
    )
    .unwrap();
    let second_cold_process = compile_file_cached(&entry, &cache_dir).unwrap();
    assert_eq!(
        second_cold_process.stats.status,
        Some(IncrementalCacheStatus::IncrementalHit)
    );
    assert!(
        second_cold_process.stats.reused_functions >= 6,
        "expected cold-process disk Tier 2 hit, got {:?}",
        second_cold_process.stats
    );
    let cold_ref = compile_file(&entry).unwrap();
    assert_eq!(eval_i32(&second_cold_process.module), eval_i32(&cold_ref));

    // Corrupt `.rilsmir` files, edit math.rils again so Tier 1 misses, and verify graceful recovery.
    for path in &mir_files {
        fs::write(path, b"CORRUPTED_RILSMIR_CACHE").unwrap();
    }
    fs::write(
        &math_path,
        "use crate::models::FACTOR;\n\npub fn scale(x: i32) -> i32 {\n    x * FACTOR + 60\n}\n\npub fn combine(a: i32, b: i32) -> i32 {\n    scale(a) + b\n}\n",
    )
    .unwrap();
    let recovered = compile_file_cached(&entry, &cache_dir).unwrap();
    assert_eq!(
        recovered.stats.status,
        Some(IncrementalCacheStatus::FullRebuild)
    );
    let cold_ref2 = compile_file(&entry).unwrap();
    assert_eq!(eval_i32(&recovered.module), eval_i32(&cold_ref2));

    // Repaired `.rilsmir` cache hits again on the next cold-process edit.
    fs::write(
        &math_path,
        "use crate::models::FACTOR;\n\npub fn scale(x: i32) -> i32 {\n    x * FACTOR + 70\n}\n\npub fn combine(a: i32, b: i32) -> i32 {\n    scale(a) + b\n}\n",
    )
    .unwrap();
    let after_repair = compile_file_cached(&entry, &cache_dir).unwrap();
    assert_eq!(
        after_repair.stats.status,
        Some(IncrementalCacheStatus::IncrementalHit)
    );
    assert!(after_repair.stats.reused_functions >= 6);
    assert_eq!(
        eval_i32(&after_repair.module),
        eval_i32(&compile_file(&entry).unwrap())
    );
}

#[test]
fn relocatable_mir_cache_survives_function_additions_signature_changes_and_struct_edits() {
    let ws = TempWorkspace::from_fixture("incremental_project");
    let entry = ws.root.join("src/main.rils");
    let math_path = ws.root.join("src/math.rils");
    let models_path = ws.root.join("src/models.rils");
    let cache_dir = ws.root.join(".rils-cache");
    let mut compiler = IncrementalCompiler::with_cache_dir(&cache_dir);

    assert_eq!(eval_i32(&compiler.compile_file(&entry).unwrap().module), 51);

    // 1. Add a brand-new function at the top of `src/math.rils` (shifts FunctionIds project-wide).
    fs::write(
        &math_path,
        "use crate::models::FACTOR;\n\npub fn bonus_shift(z: i32) -> i32 {\n    z + 7\n}\n\npub fn scale(x: i32) -> i32 {\n    x * FACTOR + 2\n}\n\npub fn combine(a: i32, b: i32) -> i32 {\n    scale(a) + bonus_shift(b)\n}\n",
    )
    .unwrap();
    let after_add = compiler.compile_file(&entry).unwrap();
    assert_eq!(
        after_add.stats.status,
        Some(IncrementalCacheStatus::IncrementalHit)
    );
    assert!(
        after_add.stats.reused_functions >= 6,
        "expected unrelated modules to reuse and relocate cached MIR after adding function, got {:?}",
        after_add.stats
    );
    assert_eq!(
        eval_i32(&after_add.module),
        eval_i32(&compile_file(&entry).unwrap())
    );
    assert_eq!(eval_i32(&after_add.module), 58);

    // 2. Change signature of `math::combine` and update caller in `src/main.rils`:
    //    `models` and `helpers` functions MUST remain cached and relocated.
    fs::write(
        &math_path,
        "use crate::models::FACTOR;\n\npub fn bonus_shift(z: i32) -> i32 {\n    z + 7\n}\n\npub fn scale(x: i32) -> i32 {\n    x * FACTOR + 2\n}\n\npub fn combine(a: i32, b: i32, extra: i32) -> i32 {\n    scale(a) + bonus_shift(b) + extra\n}\n",
    )
    .unwrap();
    let main_src = fs::read_to_string(&entry).unwrap();
    fs::write(
        &entry,
        main_src.replace("combine(2, 10)", "combine(2, 10, 5)"),
    )
    .unwrap();
    let after_sig = compiler.compile_file(&entry).unwrap();
    assert_eq!(
        after_sig.stats.status,
        Some(IncrementalCacheStatus::IncrementalHit)
    );
    assert!(
        after_sig.stats.reused_functions >= 6,
        "expected unrelated modules to stay cached on signature change, got {:?}",
        after_sig.stats
    );
    assert_eq!(
        eval_i32(&after_sig.module),
        eval_i32(&compile_file(&entry).unwrap())
    );
    assert_eq!(eval_i32(&after_sig.module), 63);

    // 3. Edit `struct Counter` fields in `src/models.rils`: functions using `Counter` recompile,
    //    while unrelated functions in `helpers.rils` and `math.rils` remain reused!
    let models_src = fs::read_to_string(&models_path)
        .unwrap()
        .replace("\r\n", "\n");
    let models_v2 = models_src
        .replace(
            "pub struct Counter {\n    pub value: i32,\n}",
            "pub struct Counter {\n    pub value: i32,\n    pub bias: i32,\n}",
        )
        .replace(
            "Counter { value: value }",
            "Counter { value: value, bias: 10 }",
        )
        .replace("self.value * FACTOR + 1", "self.value * FACTOR + self.bias");
    fs::write(&models_path, models_v2).unwrap();
    let after_struct = compiler.compile_file(&entry).unwrap();
    assert_eq!(
        after_struct.stats.status,
        Some(IncrementalCacheStatus::IncrementalHit)
    );
    assert!(
        after_struct.stats.reused_functions >= 4,
        "expected helpers/math functions not using Counter to stay cached, got {:?}",
        after_struct.stats
    );
    assert_eq!(
        eval_i32(&after_struct.module),
        eval_i32(&compile_file(&entry).unwrap())
    );
    assert_eq!(eval_i32(&after_struct.module), 72);
}

#[test]
fn multi_package_dependency_project_reuses_dependency_units_across_sessions_and_cold_processes() {
    let ws = TempWorkspace::empty();
    let dep_root = ws.root.join("libdata");
    let dep_src = dep_root.join("src");
    let app_root = ws.root.join("app");
    let app_src = app_root.join("src");
    fs::create_dir_all(&dep_src).unwrap();
    fs::create_dir_all(&app_src).unwrap();

    fs::write(
        dep_root.join("rils.toml"),
        "[project]\nname = \"libdata\"\nsrc = \"src\"\n",
    )
    .unwrap();
    fs::write(dep_src.join("lib.rils"), "pub mod calc;\n").unwrap();
    fs::write(
        dep_src.join("calc.rils"),
        "pub fn double(x: i32) -> i32 { x * 2 }\npub fn triple(x: i32) -> i32 { x * 3 }\npub fn mix(a: i32, b: i32) -> i32 { double(a) + triple(b) }\n",
    )
    .unwrap();

    fs::write(
        app_root.join("rils.toml"),
        "[project]\nname = \"app\"\nsrc = \"src\"\n\n[dependencies]\nlibdata = { path = \"../libdata\" }\n",
    )
    .unwrap();
    let entry = app_src.join("main.rils");
    fs::write(
        &entry,
        "use libdata::calc::mix;\nfn run() -> i32 { mix(4, 5) }\nrun()\n",
    )
    .unwrap();
    let cache_dir = ws.root.join(".cache");

    // Cold build.
    let first = compile_file_cached(&entry, &cache_dir).unwrap();
    assert_eq!(eval_i32(&first.module), 23);

    // Edit ONLY app/src/main.rils and compile in a fresh cold process -> all 3 libdata functions reuse!
    fs::write(
        &entry,
        "use libdata::calc::mix;\nfn run() -> i32 { mix(4, 5) + 100 }\nrun()\n",
    )
    .unwrap();
    let app_edit = compile_file_cached(&entry, &cache_dir).unwrap();
    assert_eq!(
        app_edit.stats.status,
        Some(IncrementalCacheStatus::IncrementalHit)
    );
    assert!(
        app_edit.stats.reused_functions >= 3,
        "expected all unchanged libdata dependency functions to hit disk MIR cache, got {:?}",
        app_edit.stats
    );
    assert_eq!(eval_i32(&app_edit.module), 123);

    // Edit dependency `libdata/src/calc.rils` -> invalidates dependency and updates result.
    fs::write(
        dep_src.join("calc.rils"),
        "pub fn double(x: i32) -> i32 { x * 20 }\npub fn triple(x: i32) -> i32 { x * 3 }\npub fn mix(a: i32, b: i32) -> i32 { double(a) + triple(b) }\n",
    )
    .unwrap();
    let dep_edit = compile_file_cached(&entry, &cache_dir).unwrap();
    assert_eq!(
        eval_i32(&dep_edit.module),
        eval_i32(&compile_file(&entry).unwrap())
    );
    assert_eq!(eval_i32(&dep_edit.module), 195);
}

#[test]
#[ignore = "manual release timing probe for multi-module incremental compilation"]
fn measure_multi_module_incremental_speedup() {
    use std::time::Instant;

    let ws = TempWorkspace::empty();
    let src_dir = ws.root.join("src");
    fs::create_dir_all(&src_dir).unwrap();
    fs::write(
        ws.root.join("rils.toml"),
        "[project]\nname = \"bench_inc\"\nsrc = \"src\"\n",
    )
    .unwrap();

    let module_count = 40;
    let fns_per_module = 10;
    let mut main_uses = String::new();
    let mut main_body = String::from("fn run() -> i32 {\n    let mut total: i32 = 0;\n");
    for m in 0..module_count {
        let mut content = String::new();
        for f in 0..fns_per_module {
            content.push_str(&format!(
                "pub fn m{m}_f{f}(x: i32) -> i32 {{\n    let mut acc: i32 = x + {m};\n    let mut i: i32 = 0;\n    while i < 4 {{\n        acc = acc + i * ({f} + 1);\n        i = i + 1;\n    }}\n    acc\n}}\n\n"
            ));
        }
        fs::write(src_dir.join(format!("mod_{m:02}.rils")), content).unwrap();
        main_uses.push_str(&format!("use crate::mod_{m:02}::m{m}_f0;\n"));
        main_body.push_str(&format!("    total = total + m{m}_f0({m});\n"));
    }
    main_body.push_str("    total\n}\nrun()\n");
    let entry = src_dir.join("main.rils");
    fs::write(&entry, format!("{main_uses}\n{main_body}")).unwrap();
    let cache_dir = ws.root.join(".cache");

    // Cold compile_file
    let cold_t0 = Instant::now();
    let cold = compile_file(&entry).unwrap();
    let cold_ms = cold_t0.elapsed().as_secs_f64() * 1000.0;

    // First IncrementalCompiler build (cold session + writes Tier 1 & Tier 2 disk caches)
    let mut compiler = IncrementalCompiler::with_cache_dir(&cache_dir);
    let inc_cold_t0 = Instant::now();
    let first = compiler.compile_file(&entry).unwrap();
    let inc_cold_ms = inc_cold_t0.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(eval_i32(&first.module), eval_i32(&cold));

    // Tier 1: In-memory ArtifactHit
    let t1_mem_t0 = Instant::now();
    let t1_mem = compiler.compile_file(&entry).unwrap();
    let t1_mem_ms = t1_mem_t0.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(
        t1_mem.stats.status,
        Some(IncrementalCacheStatus::ArtifactHit)
    );

    // Tier 1: Fresh-process Disk ArtifactHit
    let t1_disk_t0 = Instant::now();
    let t1_disk = compile_file_cached(&entry, &cache_dir).unwrap();
    let t1_disk_ms = t1_disk_t0.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(
        t1_disk.stats.status,
        Some(IncrementalCacheStatus::ArtifactHit)
    );

    // Tier 2 (warm session): Single-file body edit in mod_00.rils
    let target_mod = src_dir.join("mod_00.rils");
    let original = fs::read_to_string(&target_mod).unwrap();
    let edited = original.replacen("while i < 4", "while i < 5", 1);
    fs::write(&target_mod, &edited).unwrap();

    let t2_t0 = Instant::now();
    let t2 = compiler.compile_file(&entry).unwrap();
    let t2_ms = t2_t0.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(
        t2.stats.status,
        Some(IncrementalCacheStatus::IncrementalHit)
    );
    assert_eq!(t2.stats.reparsed_files, 1);

    // Tier 2 (warm session): Add brand-new function in mod_00.rils (shifts FunctionIds & spans!)
    let added = format!("pub fn brand_new_helper(x: i32) -> i32 {{ x + 42 }}\n\n{edited}");
    fs::write(&target_mod, &added).unwrap();
    let t2_add_t0 = Instant::now();
    let t2_add = compiler.compile_file(&entry).unwrap();
    let t2_add_ms = t2_add_t0.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(
        t2_add.stats.status,
        Some(IncrementalCacheStatus::IncrementalHit)
    );

    // Tier 2 (COLD PROCESS via disk .rilsmir): Edit mod_00.rils and run fresh `compile_file_cached`
    let edited_cold = added.replacen("x + 42", "x + 99", 1);
    fs::write(&target_mod, &edited_cold).unwrap();
    let t2_cold_t0 = Instant::now();
    let t2_cold = compile_file_cached(&entry, &cache_dir).unwrap();
    let t2_cold_ms = t2_cold_t0.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(
        t2_cold.stats.status,
        Some(IncrementalCacheStatus::IncrementalHit)
    );

    eprintln!(
        "\n[incremental-bench 40 modules / {} fns]\n  cold compile_file:           {cold_ms:.2} ms\n  inc first full build:        {inc_cold_ms:.2} ms\n  Tier 2 cold-process .rilsmir: {t2_cold_ms:.2} ms (reused {}/{} fns, {:.2}x vs cold)\n  Tier 2 warm new-fn/sig edit: {t2_add_ms:.2} ms (reused {}/{} fns, {:.2}x vs cold)\n  Tier 2 warm 1-file body:     {t2_ms:.2} ms (reused {}/{} fns, {:.2}x vs cold)\n  Tier 1 disk hit:             {t1_disk_ms:.2} ms ({:.2}x vs cold)\n  Tier 1 memory hit:           {t1_mem_ms:.2} ms ({:.2}x vs cold)\n",
        t2.stats.total_functions,
        t2_cold.stats.reused_functions,
        t2_cold.stats.total_functions,
        cold_ms / t2_cold_ms,
        t2_add.stats.reused_functions,
        t2_add.stats.total_functions,
        cold_ms / t2_add_ms,
        t2.stats.reused_functions,
        t2.stats.total_functions,
        cold_ms / t2_ms,
        cold_ms / t1_disk_ms,
        cold_ms / t1_mem_ms,
    );
}
