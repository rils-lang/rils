use std::{fs, path::PathBuf};

use rils_driver::{ProjectSources, discover_entry_project, load_file_modules};
use rils_frontend::macros::STANDARD_NATIVE_MACROS;

#[test]
fn prepares_a_legacy_module_tree_without_a_backend() {
    let entry =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/module_tree/main.rils");
    let project = discover_entry_project(&entry).expect("legacy entry should form a project");
    let source = fs::read_to_string(&entry).expect("fixture entry should be readable");
    let mut sources = ProjectSources::default();
    sources.register_project(&project);
    let source_id = sources.register_source(&entry, &source);
    let mut program = sources
        .parse(source_id, STANDARD_NATIVE_MACROS)
        .expect("fixture entry should parse");

    load_file_modules(
        &mut program,
        &entry,
        &project,
        STANDARD_NATIVE_MACROS,
        &mut sources,
        true,
    )
    .expect("module tree should load");

    assert!(
        sources
            .session()
            .project_syntax(sources.project_id())
            .is_some()
    );
    assert!(program.statements.len() >= 2);
}

#[test]
fn relative_and_absolute_paths_reuse_the_same_source_id() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let absolute = manifest_dir.join("tests/fixtures/module_tree/main.rils");
    let dot_segment = manifest_dir.join("tests/fixtures/module_tree/../module_tree/main.rils");
    let text = fs::read_to_string(&absolute).expect("fixture entry should be readable");

    let mut sources = ProjectSources::default();
    let first = sources.register_source(&absolute, &text);
    let second = sources.register_source(&dot_segment, &text);
    assert_eq!(first, second);

    // Even for non-existent paths where `canonicalize()` fails, normalized paths collide cleanly.
    let virtual_a = manifest_dir.join("tests/fixtures/__nonexistent_dir__/main.rils");
    let virtual_b = manifest_dir.join("tests/fixtures/./__nonexistent_dir__/main.rils");
    let id_a = sources.register_source(&virtual_a, "1\n");
    let id_b = sources.register_source(&virtual_b, "1\n");
    assert_eq!(id_a, id_b);
}
