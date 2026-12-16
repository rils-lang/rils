use std::{
    fs, io,
    path::{Path, PathBuf},
};

use crate::{
    DEFAULT_HOST_MANIFEST_DIR, DEFAULT_HOST_MANIFEST_PATHS, ModuleFileLookup, PROJECT_FILE_NAME,
    ParentModuleKind,
    error::{ProjectError, project_error},
    paths::{is_module_identifier, normalize_path},
};

pub fn is_valid_module_identifier(name: &str, allow_reserved: bool) -> bool {
    is_module_identifier(name, allow_reserved)
}

/// Discover a named crate-root file (`lib.rils` or `main.rils`) directly under `source_roots`.
pub(crate) fn discover_named_root(
    source_roots: &[PathBuf],
    file_name: &str,
    label: &str,
) -> Result<Option<PathBuf>, ProjectError> {
    let mut found = Vec::new();
    for root in source_roots {
        let candidate = root.join(file_name);
        if candidate.is_file() {
            let normalized = normalize_path(&candidate);
            if !found.contains(&normalized) {
                found.push(normalized);
            }
        }
    }
    match found.len() {
        0 => Ok(None),
        1 => Ok(Some(found.remove(0))),
        _ => Err(project_error(format!(
            "{label} `{file_name}` is provided by both `{}` and `{}`",
            found[0].display(),
            found[1].display()
        ))),
    }
}

/// Collect `.rils` source files across `source_roots` for tooling and file watching.
/// Skips `prelude.rils`, and skips top-level `main.rils` when `skip_bin_root` is true (dependencies).
pub(crate) fn collect_source_files(
    source_roots: &[PathBuf],
    skip_bin_root: bool,
) -> Result<Vec<PathBuf>, ProjectError> {
    let mut result = Vec::new();
    for source_root in source_roots {
        let mut files = Vec::new();
        collect_rils_files(source_root, &mut files).map_err(|error| {
            project_error(format!(
                "failed to scan script path `{}`: {error}",
                source_root.display()
            ))
        })?;
        for path in files {
            if path.file_name().is_some_and(|name| name == "prelude.rils") {
                continue;
            }
            if skip_bin_root
                && path.parent() == Some(source_root.as_path())
                && path.file_name().is_some_and(|name| name == "main.rils")
            {
                continue;
            }
            let normalized = normalize_path(&path);
            if !result.contains(&normalized) {
                result.push(normalized);
            }
        }
    }
    result.sort();
    Ok(result)
}

/// Resolve an external `mod <child_name>;` declaration against the filesystem using Rust 2018 rules.
pub fn resolve_child_module_file(
    parent_file: &Path,
    kind: ParentModuleKind,
    inline_ancestors: &[String],
    source_roots: &[PathBuf],
    child_name: &str,
) -> ModuleFileLookup {
    let parent_dir = parent_file
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf();
    let mut base_dirs: Vec<PathBuf> = match kind {
        ParentModuleKind::CrateRoot => {
            let mut dirs = Vec::new();
            let normalized_parent = normalize_path(&parent_dir);
            if source_roots.is_empty() {
                dirs.push(normalized_parent);
            } else {
                let parent_in_roots = source_roots
                    .iter()
                    .any(|root| normalize_path(root) == normalized_parent);
                if !parent_in_roots {
                    dirs.push(normalized_parent);
                }
                for root in source_roots {
                    let normalized = normalize_path(root);
                    if !dirs.contains(&normalized) {
                        dirs.push(normalized);
                    }
                }
            }
            dirs
        }
        ParentModuleKind::DirectoryMod => vec![normalize_path(&parent_dir)],
        ParentModuleKind::FileMod => {
            let stem = parent_file
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or_default();
            vec![normalize_path(&parent_dir.join(stem))]
        }
    };
    for dir in &mut base_dirs {
        for ancestor in inline_ancestors {
            dir.push(ancestor);
        }
    }
    let mut candidates = Vec::new();
    let mut found = Vec::new();
    let mut found_keys = Vec::new();
    for dir in base_dirs {
        for candidate in [
            dir.join(format!("{child_name}.rils")),
            dir.join(child_name).join("mod.rils"),
        ] {
            let normalized = normalize_path(&candidate);
            if !candidates.contains(&normalized) {
                candidates.push(normalized.clone());
            }
            if normalized.is_file() {
                let key = fs::canonicalize(&normalized).unwrap_or_else(|_| normalized.clone());
                if !found_keys.contains(&key) {
                    found_keys.push(key);
                    found.push(normalized);
                }
            }
        }
    }
    match found.len() {
        0 => ModuleFileLookup::Missing { candidates },
        1 => ModuleFileLookup::Found(found.remove(0)),
        _ => ModuleFileLookup::Ambiguous { candidates: found },
    }
}

pub(crate) fn resolve_host_manifests(
    root: &Path,
    source_roots: &[PathBuf],
    configured_manifests: Vec<PathBuf>,
    configured_manifest_dirs: &[PathBuf],
) -> Result<Vec<PathBuf>, ProjectError> {
    if configured_manifests.is_empty() && configured_manifest_dirs.is_empty() {
        discover_default_host_manifests(root, source_roots)
    } else {
        discover_configured_host_manifests(configured_manifests, configured_manifest_dirs)
    }
}

pub(crate) fn discover_default_host_manifests(
    root: &Path,
    source_roots: &[PathBuf],
) -> Result<Vec<PathBuf>, ProjectError> {
    let default_dir = root.join(DEFAULT_HOST_MANIFEST_DIR);
    if default_dir.is_dir() {
        return collect_manifest_files(&default_dir);
    }
    Ok(std::iter::once(root)
        .chain(source_roots.iter().map(PathBuf::as_path))
        .flat_map(|base| {
            DEFAULT_HOST_MANIFEST_PATHS
                .iter()
                .map(move |relative| base.join(relative))
        })
        .find(|candidate| candidate.is_file())
        .into_iter()
        .collect())
}

pub(crate) fn discover_configured_host_manifests(
    manifests: Vec<PathBuf>,
    directories: &[PathBuf],
) -> Result<Vec<PathBuf>, ProjectError> {
    let mut discovered = manifests;
    for directory in directories {
        discovered.extend(collect_manifest_files(directory)?);
    }
    discovered.sort();
    discovered.dedup();
    Ok(discovered)
}

pub(crate) fn collect_manifest_files(root: &Path) -> Result<Vec<PathBuf>, ProjectError> {
    if !root.is_dir() {
        return Err(project_error(format!(
            "host manifest directory `{}` is not a directory",
            root.display()
        )));
    }
    let mut output = Vec::new();
    collect_files_with_extension(root, "rilshm", &mut output).map_err(|error| {
        project_error(format!(
            "failed to scan host manifest directory `{}`: {error}",
            root.display()
        ))
    })?;
    output.sort();
    Ok(output)
}

fn collect_files_with_extension(
    root: &Path,
    extension: &str,
    output: &mut Vec<PathBuf>,
) -> io::Result<()> {
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            collect_files_with_extension(&path, extension, output)?;
        } else if file_type.is_file() && path.extension().is_some_and(|actual| actual == extension)
        {
            output.push(path);
        }
    }
    Ok(())
}

fn collect_rils_files(root: &Path, output: &mut Vec<PathBuf>) -> io::Result<()> {
    if !root.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("script path `{}` is not a directory", root.display()),
        ));
    }
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            if !matches!(
                entry.file_name().to_str(),
                Some(".git" | ".rils" | "target" | "node_modules" | "dist" | "Library")
            ) && !path.join(PROJECT_FILE_NAME).is_file()
            {
                collect_rils_files(&path, output)?;
            }
        } else if file_type.is_file()
            && path
                .extension()
                .is_some_and(|extension| extension == "rils")
        {
            output.push(path);
        }
    }
    output.sort();
    Ok(())
}
