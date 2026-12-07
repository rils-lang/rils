use std::path::Path;

use rils_bytecode::{
    BytecodeHost, BytecodeModule, PruneOptions, RilsLibrary, compile, compile_file, compile_library,
};

fn project_entry() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/prune/project/src/main.rils")
}

#[test]
fn library_mode_keeps_all_exports_and_prunes_unreachable_private_items() {
    let source = r#"
const DEAD_CONST: i32 = 123;
const LIVE_CONST: i32 = 40;

#[derive(Clone, Copy, Debug)]
struct DeadPrivate {
    v: i32,
}

impl Default for DeadPrivate {
    fn default() -> DeadPrivate {
        DeadPrivate { v: 0 }
    }
}

fn dead_private_fn() -> i32 {
    let d = DeadPrivate::default();
    DEAD_CONST + d.v
}

pub fn live_api(x: i32) -> i32 {
    LIVE_CONST + x
}

pub fn other_api() -> i32 {
    live_api(2)
}
"#;
    let module = compile(source).unwrap();
    let (pruned, stats) = module.prune_with_stats(&PruneOptions::library()).unwrap();

    assert!(stats.functions_after < stats.functions_before, "{stats:?}");
    assert!(stats.types_after < stats.types_before, "{stats:?}");
    assert!(
        stats.data_slots_after < stats.data_slots_before,
        "{stats:?}"
    );
    assert!(
        stats.trait_impls_after < stats.trait_impls_before,
        "{stats:?}"
    );

    let full_bytes = pruned.to_bytes().unwrap();
    let stripped_bytes = pruned.to_stripped_bytes().unwrap();
    let reloaded = BytecodeModule::from_bytes(&full_bytes).unwrap();
    let stripped = BytecodeModule::from_bytes(&stripped_bytes).unwrap();

    for candidate in [&pruned, &reloaded, &stripped] {
        let linked = candidate.link(&BytecodeHost::standard()).unwrap();
        let mut vm = linked.instantiate().unwrap();
        let live_api = vm.typed_fn::<(i32,), i32>("live_api").unwrap();
        let other_api = vm.typed_fn::<(), i32>("other_api").unwrap();
        assert_eq!(live_api.call(&mut vm, (5,)).unwrap(), 45);
        assert_eq!(other_api.call(&mut vm, ()).unwrap(), 42);
    }
}

#[test]
fn executable_mode_prunes_unused_exports_capabilities_data_and_dead_source_files() {
    let entry = project_entry();
    let full = compile_file(&entry).unwrap();

    // Unpruned module requires std::fs capability because `api_unused` calls `probe_fs`.
    assert!(full.validate_host(&BytecodeHost::standard()).is_err());
    let mut fs_host = BytecodeHost::standard();
    fs_host.enable_standard_fs().unwrap();
    let expected: i32 = full
        .execute_with_host(&fs_host)
        .unwrap()
        .get_cloned()
        .unwrap();

    // Closed-world executable pruning (entry only):
    let (pruned, stats) = full.prune_with_stats(&PruneOptions::executable()).unwrap();
    assert!(stats.functions_after < stats.functions_before, "{stats:?}");
    assert!(stats.types_after < stats.types_before, "{stats:?}");
    assert!(
        stats.data_slots_after < stats.data_slots_before,
        "{stats:?}"
    );
    assert!(stats.imports_after < stats.imports_before, "{stats:?}");
    assert!(stats.iterators_after < stats.iterators_before, "{stats:?}");
    assert!(
        stats.trait_impls_after < stats.trait_impls_before,
        "{stats:?}"
    );
    assert!(stats.sources_after < stats.sources_before, "{stats:?}");
    assert!(
        !pruned
            .sources()
            .iter()
            .any(|src| src.name.contains("dead_mod")),
        "dead_mod.rils should be pruned from sources: {:?}",
        pruned.sources()
    );

    // Dead std::fs import was pruned: default BytecodeHost::standard() now validates and runs!
    assert!(
        !pruned
            .imports()
            .iter()
            .any(|import| import.name.starts_with("std::fs")),
        "dead std::fs import should be pruned: {:?}",
        pruned.imports()
    );
    assert!(pruned.validate_host(&BytecodeHost::standard()).is_ok());

    let bytes = pruned.to_bytes().unwrap();
    let stripped_bytes = pruned.to_stripped_bytes().unwrap();
    assert!(bytes.len() < full.to_bytes().unwrap().len());
    let reloaded = BytecodeModule::from_bytes(&bytes).unwrap();
    let stripped = BytecodeModule::from_bytes(&stripped_bytes).unwrap();

    for candidate in [&pruned, &reloaded, &stripped] {
        let actual: i32 = candidate.execute().unwrap().get_cloned().unwrap();
        assert_eq!(actual, expected);
        assert!(candidate.call("main::api_unused", Vec::new()).is_err());
        assert!(candidate.call("main::api_live", Vec::new()).is_err());
    }

    // Closed-world executable pruning with `--keep-export main::api_live`:
    let (with_api, _) = full
        .prune_with_stats(&PruneOptions::executable().with_keep_export("main::api_live"))
        .unwrap();
    assert!(
        !with_api
            .imports()
            .iter()
            .any(|import| import.name.starts_with("std::fs"))
    );
    assert!(
        !with_api
            .sources()
            .iter()
            .any(|src| src.name.contains("dead_mod"))
    );
    let reloaded_api = BytecodeModule::from_bytes(&with_api.to_bytes().unwrap()).unwrap();
    assert_eq!(
        reloaded_api.execute().unwrap().get_cloned::<i32>().unwrap(),
        expected
    );
    let linked = reloaded_api.link(&BytecodeHost::standard()).unwrap();
    let mut vm = linked.instantiate().unwrap();
    let api_live = vm.typed_fn::<(i32,), i32>("main::api_live").unwrap();
    assert_eq!(api_live.call(&mut vm, (15,)).unwrap(), 25);
    assert!(reloaded_api.call("main::api_unused", Vec::new()).is_err());
}

#[test]
fn keep_traits_retains_host_discoverable_trait_implementations_and_associated_default() {
    let source = include_str!("fixtures/prune/host_traits.rils");
    let module = compile(source).unwrap();

    let (pruned, stats) = module
        .prune_with_stats(&PruneOptions::executable().with_keep_trait("Behavior"))
        .unwrap();
    assert!(stats.functions_after < stats.functions_before, "{stats:?}");
    assert!(stats.types_after < stats.types_before, "{stats:?}");
    assert!(
        stats.trait_impls_after < stats.trait_impls_before,
        "{stats:?}"
    );

    let reloaded = BytecodeModule::from_bytes(&pruned.to_bytes().unwrap()).unwrap();
    let host = BytecodeHost::standard();
    let mut enemy = reloaded
        .construct_default_value_with_host_and_limit("Enemy", &host, 100_000)
        .unwrap();
    let hp: i32 = reloaded
        .call_trait_method_with_host_and_limit(
            "Enemy",
            "Behavior",
            "step",
            &mut enemy,
            Vec::new(),
            &host,
            100_000,
        )
        .unwrap()
        .get_cloned()
        .unwrap();
    assert_eq!(hp, 5);
    assert!(
        reloaded
            .construct_default_with_host_and_limit("DeadActor", &host, 100_000)
            .is_err()
    );
}

#[test]
fn keep_export_rejects_unknown_and_private_function_names() {
    let entry = project_entry();
    let full = compile_file(&entry).unwrap();

    let err_missing = full
        .prune(&PruneOptions::executable().with_keep_export("does_not_exist"))
        .err()
        .expect("unknown keep-export must fail");
    assert!(
        err_missing.message.contains("does_not_exist"),
        "{err_missing}"
    );

    let err_private = full
        .prune(&PruneOptions::executable().with_keep_export("dead_private_helper"))
        .err()
        .expect("private function keep-export must fail");
    assert!(
        err_private.message.contains("dead_private_helper"),
        "{err_private}"
    );
}

#[test]
fn generic_conditional_copy_and_rils_library_prune_roundtrip() {
    let lib_dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/prune/generic_copy_lib");
    let lib = compile_library(&lib_dir).unwrap();
    let (pruned_lib, stats) = lib.prune_with_stats(&PruneOptions::library()).unwrap();

    assert!(stats.functions_after < stats.functions_before, "{stats:?}");
    assert!(stats.types_after < stats.types_before, "{stats:?}");
    assert!(
        stats.trait_impls_after < stats.trait_impls_before,
        "{stats:?}"
    );

    let bytes = pruned_lib.to_bytes().unwrap();
    assert!(bytes.len() < lib.to_bytes().unwrap().len());
    let loaded = RilsLibrary::from_bytes(&bytes).unwrap();
    let linked = loaded.module().link(&BytecodeHost::standard()).unwrap();
    let mut vm = linked.instantiate().unwrap();
    let f = vm.typed_fn::<(i32,), i32>("lib::double_holder").unwrap();
    assert_eq!(f.call(&mut vm, (21,)).unwrap(), 42);
}

#[test]
fn dynamic_module_slots_shift_cleanly_when_static_data_slots_are_pruned() {
    let source = r#"
const DEAD_A: i32 = 100;
const DEAD_B: i32 = 200;
const LIVE_C: i32 = 5;

pub fn dead_fn() -> i32 {
    DEAD_A + DEAD_B
}

let top_dyn = LIVE_C + 7;
fn read_top() -> i32 {
    top_dyn + LIVE_C
}
read_top()
"#;
    let module = compile(source).unwrap();
    let expected: i32 = module.execute().unwrap().get_cloned().unwrap();
    assert_eq!(expected, 17);

    let (pruned, stats) = module
        .prune_with_stats(&PruneOptions::executable())
        .unwrap();
    assert!(
        stats.data_slots_after < stats.data_slots_before,
        "{stats:?}"
    );
    let reloaded = BytecodeModule::from_bytes(&pruned.to_bytes().unwrap()).unwrap();
    assert_eq!(
        reloaded.execute().unwrap().get_cloned::<i32>().unwrap(),
        expected
    );
}
