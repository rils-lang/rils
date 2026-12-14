use std::path::{Path, PathBuf};

use rils_project::{LanguagePackageKind, PROJECT_FILE_NAME, Project, ProjectKind, ProjectOrigin};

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
    assert!(project.module("main").is_some());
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
    assert_eq!(
        dependency.prelude,
        Some(dependency.root.join("src/prelude.rils"))
    );
    assert!(project.module("rils_for_unity::behaviour").is_some());
    assert!(project.module("rils_for_unity::utility").is_some());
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
    assert!(legacy.module("root").is_some());
    assert!(legacy.module("external_package::behaviour").is_none());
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
    let error = Project::from_file(&manifest).unwrap_err();
    assert!(
        error
            .message
            .contains("does not map to a valid module path")
    );

    let project =
        Project::from_language_package(manifest, LanguagePackageKind::StandardLibrary).unwrap();
    assert_eq!(
        project.origin(),
        ProjectOrigin::Language(LanguagePackageKind::StandardLibrary)
    );
    assert!(project.module("core::example").is_some());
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
