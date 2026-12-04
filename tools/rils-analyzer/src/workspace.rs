//! Workspace project discovery.

use std::{
    fs,
    path::{Path, PathBuf},
};

use rils_project::Project;

use crate::AnyError;

pub(crate) struct WorkspaceLoad {
    pub(crate) projects: Vec<Project>,
    pub(crate) errors: Vec<String>,
}

#[cfg(test)]
pub(crate) fn workspace_projects(root: &Path) -> Result<Vec<Project>, AnyError> {
    Ok(discover_workspace_projects(root)?.projects)
}

pub(crate) fn discover_workspace_projects(root: &Path) -> Result<WorkspaceLoad, AnyError> {
    let manifest = root.join(rils_project::PROJECT_FILE_NAME);
    if manifest.is_file() {
        return Ok(WorkspaceLoad {
            projects: vec![Project::from_file(manifest)?],
            errors: Vec::new(),
        });
    }

    // A workspace root without a manifest is kept as a legacy project for
    // loose `.rils` files.  Its recursive scan is best-effort, though: a
    // repository can contain fixtures or tooling scripts whose paths are not
    // valid module identifiers.  Do not let one such file prevent explicit
    // nested `rils.toml` projects from loading (for example the examples
    // workspace contains both `task_board` and `telemetry_pipeline`).
    let mut projects = Vec::new();
    let mut errors = Vec::new();
    match Project::from_root(root) {
        Ok(project) => projects.push(project),
        Err(error) => errors.push(format!(
            "failed to load legacy workspace root `{}`: {error}",
            root.display()
        )),
    }
    let mut manifests = Vec::new();
    collect_nested_project_manifests(root, &mut manifests, &mut errors);
    manifests.sort_by(|left, right| {
        left.components()
            .count()
            .cmp(&right.components().count())
            .then_with(|| left.cmp(right))
    });

    let mut configured_roots = Vec::new();
    for manifest in manifests {
        let project_root = manifest
            .parent()
            .expect("project manifest always has a parent");
        if configured_roots
            .iter()
            .any(|configured_root: &PathBuf| project_root.starts_with(configured_root))
        {
            continue;
        }
        match Project::from_file(&manifest) {
            Ok(project) => {
                configured_roots.push(project.root().to_path_buf());
                projects.push(project);
            }
            Err(error) => errors.push(format!("failed to load `{}`: {error}", manifest.display())),
        }
    }
    Ok(WorkspaceLoad { projects, errors })
}

pub(crate) fn collect_nested_project_manifests(
    root: &Path,
    manifests: &mut Vec<PathBuf>,
    errors: &mut Vec<String>,
) {
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) => {
            errors.push(format!("failed to scan `{}`: {error}", root.display()));
            return;
        }
    };
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                errors.push(format!(
                    "failed to read entry in `{}`: {error}",
                    root.display()
                ));
                continue;
            }
        };
        let path = entry.path();
        let file_type = match entry.file_type() {
            Ok(file_type) => file_type,
            Err(error) => {
                errors.push(format!("failed to inspect `{}`: {error}", path.display()));
                continue;
            }
        };
        if !file_type.is_dir() {
            continue;
        }
        if matches!(
            entry.file_name().to_str(),
            Some(".git" | ".rils" | "target" | "node_modules" | "dist" | "Library")
        ) {
            continue;
        }
        let manifest = path.join(rils_project::PROJECT_FILE_NAME);
        if manifest.is_file() {
            manifests.push(manifest);
            continue;
        }
        collect_nested_project_manifests(&path, manifests, errors);
    }
}
