use std::path::{Path, PathBuf};

use rils_project::{
    LanguagePackageKind, ModuleFileLookup, PROJECT_FILE_NAME, ParentModuleKind, Project,
    ProjectKind, ProjectOrigin, StdPermissions, is_valid_module_identifier,
    resolve_child_module_file,
};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

#[test]
fn loads_complete_configured_project() {
    let root = fixture("full_project");
    let project = Project::discover(root.join("scripts/main.rils"), None).unwrap();

    assert_eq!(project.name(), "unity_game");
    assert_eq!(project.kind(), ProjectKind::Lib);
    assert_eq!(
        project.bin_root(),
        Some(root.join("scripts/main.rils").as_path())
    );
    assert_eq!(
        project.prelude(),
        Some(root.join("scripts/prelude.rils").as_path())
    );
    assert_eq!(project.host_manifests().len(), 2);
    let dependency = project.dependency("rils_for_unity").unwrap();

    assert_eq!(
        dependency.source_roots,
        vec![
            dependency.root.join("src"),
            dependency.root.join("extra-src"),
        ]
    );
    assert_eq!(dependency.lib_root, dependency.root.join("src/lib.rils"));
    assert_eq!(
        dependency.prelude,
        Some(dependency.root.join("src/prelude.rils"))
    );
    assert!(
        dependency
            .source_files
            .contains(&dependency.root.join("src/behaviour.rils"))
    );
    assert!(
        dependency
            .source_files
            .contains(&dependency.root.join("extra-src/utility.rils"))
    );
    assert_eq!(project.dependencies().len(), 1);
    assert_eq!(
        project.unity_binding_assemblies(),
        ["UnityEngine.CoreModule"]
    );
}

#[test]
fn discovers_default_manifest_fragments_in_stable_order() {
    let root = fixture("default_manifests");
    let project = Project::from_file(root.join(PROJECT_FILE_NAME)).unwrap();

    assert_eq!(project.host_manifests().len(), 2);
    assert!(project.host_manifests()[0] < project.host_manifests()[1]);
}

#[test]
fn legacy_root_skips_nested_configured_projects() {
    let legacy_root = fixture("legacy_root");
    let legacy = Project::from_root(&legacy_root).unwrap();
    assert!(legacy.contains_source_file(legacy_root.join("root.rils")));
    assert!(!legacy.contains_source_file(legacy_root.join("external-package/src/behaviour.rils")));
}

#[test]
fn rejects_an_invalid_project_name() {
    let error =
        Project::from_file(fixture("invalid_project").join("invalid-project.toml")).unwrap_err();

    assert!(error.message.contains("must be a valid Rils identifier"));
}

#[test]
fn only_a_trusted_loader_can_open_reserved_language_modules() {
    let manifest = fixture("language_package").join(PROJECT_FILE_NAME);
    let workspace = Project::from_file(&manifest).unwrap();
    assert_eq!(workspace.origin(), ProjectOrigin::Workspace);
    assert!(!is_valid_module_identifier("core", false));
    assert!(is_valid_module_identifier("core", true));

    let project =
        Project::from_language_package(manifest, LanguagePackageKind::StandardLibrary).unwrap();
    assert_eq!(
        project.origin(),
        ProjectOrigin::Language(LanguagePackageKind::StandardLibrary)
    );
    assert!(project.contains_source_file(fixture("language_package").join("core/example.rils")));
}

#[test]
fn loads_extension_package_host_manifests_and_required_capabilities() {
    let root = fixture("extension_package");
    let project = Project::from_file(root.join(PROJECT_FILE_NAME)).unwrap();

    assert_eq!(project.name(), "app_with_extensions");
    assert_eq!(project.kind(), ProjectKind::Bin);

    let ext_process = project.dependency("ext_process").unwrap();
    let expected_process_manifest = ext_process.root.join("manifest/process.rilshm");
    assert_eq!(
        ext_process.host_manifests,
        vec![expected_process_manifest.clone()]
    );
    assert_eq!(
        ext_process.required_capabilities,
        vec!["app::core".to_owned(), "std::process".to_owned()]
    );

    let ext_default = project.dependency("ext_default").unwrap();
    let expected_default_manifest = ext_default.root.join(".rils/manifest/default_ext.rilshm");
    assert_eq!(
        ext_default.host_manifests,
        vec![expected_default_manifest.clone()]
    );
    assert_eq!(
        ext_default.required_capabilities,
        vec!["ext::default".to_owned()]
    );

    let mut expected_manifests = vec![expected_process_manifest, expected_default_manifest];
    expected_manifests.sort();
    assert_eq!(project.host_manifests(), expected_manifests.as_slice());
    assert_eq!(
        project.required_capabilities(),
        ["app::core", "ext::default", "std::process"]
    );
}

#[test]
fn rejects_invalid_host_capabilities_and_escaping_dependency_manifests() {
    let cases = [
        (
            "invalid_project/invalid-empty-capability.toml",
            "host capability cannot be empty",
        ),
        (
            "invalid_project/invalid-whitespace-capability.toml",
            "cannot contain whitespace or control characters",
        ),
        (
            "invalid_project/invalid-duplicate-capability.toml",
            "is configured more than once",
        ),
        (
            "invalid_project/dep_manifest_escape/rils.toml",
            "dependency host manifest",
        ),
    ];

    for (relative, expected) in cases {
        let error = Project::from_file(fixture(relative)).unwrap_err();
        assert!(
            error.message.contains(expected),
            "{relative}: expected error containing `{expected}`, got `{}`",
            error.message
        );
    }
}

#[test]
fn resolves_child_module_files_with_rust_2018_rules_and_skips_dependency_main() {
    let root = std::env::temp_dir().join(format!("rils_project_mod_lookup_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let dep = root.join("dep");
    let app = root.join("app");
    std::fs::create_dir_all(dep.join("src/nested")).unwrap();
    std::fs::create_dir_all(dep.join("src/dirmod")).unwrap();
    std::fs::create_dir_all(dep.join("src/ambig")).unwrap();
    std::fs::create_dir_all(app.join("src")).unwrap();

    std::fs::write(
        dep.join("rils.toml"),
        "[project]\nname = \"dep\"\nsrc = \"src\"\n\n[lib]\npath = \"src/custom_lib.rils\"\n",
    )
    .unwrap();
    std::fs::write(dep.join("src/custom_lib.rils"), "pub mod nested;\n").unwrap();
    std::fs::write(dep.join("src/main.rils"), "fn main() {}\n").unwrap();
    std::fs::write(dep.join("src/nested.rils"), "pub mod leaf;\n").unwrap();
    std::fs::write(
        dep.join("src/nested/leaf.rils"),
        "pub fn v() -> i32 { 1 }\n",
    )
    .unwrap();
    std::fs::write(dep.join("src/dirmod/mod.rils"), "pub mod inner;\n").unwrap();
    std::fs::write(
        dep.join("src/dirmod/inner.rils"),
        "pub fn w() -> i32 { 2 }\n",
    )
    .unwrap();
    std::fs::write(dep.join("src/ambig.rils"), "").unwrap();
    std::fs::write(dep.join("src/ambig/mod.rils"), "").unwrap();

    std::fs::write(
        app.join("rils.toml"),
        "[project]\nname = \"app\"\nsrc = \"src\"\n\n[dependencies]\ndep = { path = \"../dep\" }\n",
    )
    .unwrap();
    std::fs::write(app.join("src/main.rils"), "fn main() {}\n").unwrap();

    let project = Project::from_file(app.join("rils.toml")).unwrap();
    let dep_info = project.dependency("dep").unwrap();
    assert_eq!(dep_info.lib_root, dep.join("src/custom_lib.rils"));
    assert!(
        !dep_info.source_files.contains(&dep.join("src/main.rils")),
        "dependency main.rils must not be exported in source_files"
    );

    let roots = &dep_info.source_roots;
    assert_eq!(
        resolve_child_module_file(
            &dep.join("src/custom_lib.rils"),
            ParentModuleKind::CrateRoot,
            &[],
            roots,
            "nested",
        ),
        ModuleFileLookup::Found(dep.join("src/nested.rils"))
    );
    assert_eq!(
        resolve_child_module_file(
            &dep.join("src/nested.rils"),
            ParentModuleKind::FileMod,
            &[],
            roots,
            "leaf",
        ),
        ModuleFileLookup::Found(dep.join("src/nested/leaf.rils"))
    );
    assert_eq!(
        resolve_child_module_file(
            &dep.join("src/dirmod/mod.rils"),
            ParentModuleKind::DirectoryMod,
            &[],
            roots,
            "inner",
        ),
        ModuleFileLookup::Found(dep.join("src/dirmod/inner.rils"))
    );
    assert_eq!(
        resolve_child_module_file(
            &dep.join("src/custom_lib.rils"),
            ParentModuleKind::CrateRoot,
            &["nested".to_owned()],
            roots,
            "leaf",
        ),
        ModuleFileLookup::Found(dep.join("src/nested/leaf.rils"))
    );
    assert!(matches!(
        resolve_child_module_file(
            &dep.join("src/custom_lib.rils"),
            ParentModuleKind::CrateRoot,
            &[],
            roots,
            "ambig",
        ),
        ModuleFileLookup::Ambiguous { .. }
    ));
    assert!(matches!(
        resolve_child_module_file(
            &dep.join("src/custom_lib.rils"),
            ParentModuleKind::CrateRoot,
            &[],
            roots,
            "missing",
        ),
        ModuleFileLookup::Missing { .. }
    ));

    // Dependency without lib.rils or [lib].path must be rejected cleanly.
    let no_lib_dep = root.join("no_lib");
    let no_lib_app = root.join("no_lib_app");
    std::fs::create_dir_all(no_lib_dep.join("src")).unwrap();
    std::fs::create_dir_all(no_lib_app.join("src")).unwrap();
    std::fs::write(
        no_lib_dep.join("rils.toml"),
        "[project]\nname = \"no_lib\"\nsrc = \"src\"\n",
    )
    .unwrap();
    std::fs::write(no_lib_dep.join("src/main.rils"), "fn main() {}\n").unwrap();
    std::fs::write(
        no_lib_app.join("rils.toml"),
        "[project]\nname = \"no_lib_app\"\nsrc = \"src\"\n\n[dependencies]\nno_lib = { path = \"../no_lib\" }\n",
    )
    .unwrap();
    let error = Project::from_file(no_lib_app.join("rils.toml")).unwrap_err();
    assert!(
        error.message.contains("library root") || error.message.contains("lib.rils"),
        "unexpected error: {}",
        error.message
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn parses_and_validates_std_permissions_config_and_cli_lists() {
    let root =
        std::env::temp_dir().join(format!("rils_project_permissions_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);

    // Default project without [permissions] is AllowAll.
    let default_dir = root.join("default_app");
    std::fs::create_dir_all(default_dir.join("src")).unwrap();
    std::fs::write(
        default_dir.join("rils.toml"),
        "[project]\nname = \"default_app\"\nsrc = \"src\"\n",
    )
    .unwrap();
    std::fs::write(default_dir.join("src/main.rils"), "fn main() {}\n").unwrap();
    let default_project = Project::from_file(default_dir.join("rils.toml")).unwrap();
    assert_eq!(default_project.std_permissions(), &StdPermissions::AllowAll);
    assert!(default_project.std_permissions().allows("std::io"));
    assert!(default_project.std_permissions().allows("std::fs"));
    assert!(default_project.std_permissions().allows("std::env"));
    assert!(default_project.std_permissions().allows("std::process"));
    assert!(default_project.std_permissions().allows("std::time"));

    // Allowlist accepts both short and full capability names.
    let allow_dir = root.join("allow_app");
    std::fs::create_dir_all(allow_dir.join("src")).unwrap();
    std::fs::write(
        allow_dir.join("rils.toml"),
        "[project]\nname = \"allow_app\"\nsrc = \"src\"\n\n[permissions]\nallow = [\"io\", \"std::env\"]\n",
    )
    .unwrap();
    std::fs::write(allow_dir.join("src/main.rils"), "fn main() {}\n").unwrap();
    let allow_project = Project::from_file(allow_dir.join("rils.toml")).unwrap();
    assert!(allow_project.std_permissions().allows("std::io"));
    assert!(allow_project.std_permissions().allows("std::env"));
    assert!(!allow_project.std_permissions().allows("std::fs"));
    assert!(!allow_project.std_permissions().allows("std::process"));

    // Denylist blocks listed capabilities while keeping others open.
    let deny_dir = root.join("deny_app");
    std::fs::create_dir_all(deny_dir.join("src")).unwrap();
    std::fs::write(
        deny_dir.join("rils.toml"),
        "[project]\nname = \"deny_app\"\nsrc = \"src\"\n\n[permissions]\ndeny = [\"process\", \"std::fs\"]\n",
    )
    .unwrap();
    std::fs::write(deny_dir.join("src/main.rils"), "fn main() {}\n").unwrap();
    let deny_project = Project::from_file(deny_dir.join("rils.toml")).unwrap();
    assert!(deny_project.std_permissions().allows("std::io"));
    assert!(deny_project.std_permissions().allows("std::env"));
    assert!(!deny_project.std_permissions().allows("std::fs"));
    assert!(!deny_project.std_permissions().allows("std::process"));

    // Rejects specifying both allow and deny together.
    let both_dir = root.join("both_app");
    std::fs::create_dir_all(both_dir.join("src")).unwrap();
    std::fs::write(
        both_dir.join("rils.toml"),
        "[project]\nname = \"both_app\"\nsrc = \"src\"\n\n[permissions]\nallow = [\"io\"]\ndeny = [\"process\"]\n",
    )
    .unwrap();
    let both_err = Project::from_file(both_dir.join("rils.toml")).unwrap_err();
    assert!(both_err.message.contains("cannot specify both"));

    // Rejects unknown capability names.
    let unknown_dir = root.join("unknown_app");
    std::fs::create_dir_all(unknown_dir.join("src")).unwrap();
    std::fs::write(
        unknown_dir.join("rils.toml"),
        "[project]\nname = \"unknown_app\"\nsrc = \"src\"\n\n[permissions]\ndeny = [\"std::net\"]\n",
    )
    .unwrap();
    let unknown_err = Project::from_file(unknown_dir.join("rils.toml")).unwrap_err();
    assert!(unknown_err.message.contains("unknown std capability"));

    // CLI parsers handle short names, canonical names, `none`, and reject invalid items.
    let cli_allow = StdPermissions::parse_cli_allow("io, std::process").unwrap();
    assert!(cli_allow.allows("std::io"));
    assert!(cli_allow.allows("std::process"));
    assert!(!cli_allow.allows("std::fs"));
    assert!(!cli_allow.allows("std::env"));

    let cli_none = StdPermissions::parse_cli_allow("none").unwrap();
    for cap in [
        "std::io",
        "std::fs",
        "std::env",
        "std::process",
        "std::time",
    ] {
        assert!(!cli_none.allows(cap));
    }

    let cli_deny = StdPermissions::parse_cli_deny("fs,process,time").unwrap();
    assert!(cli_deny.allows("std::io"));
    assert!(cli_deny.allows("std::env"));
    assert!(!cli_deny.allows("std::fs"));
    assert!(!cli_deny.allows("std::process"));
    assert!(!cli_deny.allows("std::time"));

    assert!(StdPermissions::parse_cli_allow("bogus").is_err());
    assert!(StdPermissions::parse_cli_deny("std::bogus").is_err());

    let _ = std::fs::remove_dir_all(&root);
}
