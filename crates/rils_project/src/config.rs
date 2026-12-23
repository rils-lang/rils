use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

use serde::Deserialize;

use crate::{
    PROJECT_FILE_NAME, ProjectDependency, ProjectKind,
    error::{ProjectError, project_error},
    files,
    paths::{absolutize, is_identifier, normalize_under_root},
    project::ProjectBuild,
};

const MAX_CAPABILITY_BYTES: usize = 1_024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectConfig {
    project: Option<ProjectSection>,
    host: Option<HostSection>,
    #[serde(default)]
    permissions: Option<PermissionsSection>,
    #[serde(default)]
    dependencies: BTreeMap<String, DependencySection>,
    #[serde(default)]
    lib: Option<LibSection>,
    unity: Option<UnitySection>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectSection {
    name: String,
    #[serde(default)]
    src: SourcePaths,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum SourcePaths {
    One(PathBuf),
    Many(Vec<PathBuf>),
}

impl Default for SourcePaths {
    fn default() -> Self {
        Self::Many(Vec::new())
    }
}

impl SourcePaths {
    fn into_paths(self) -> Vec<PathBuf> {
        match self {
            Self::One(path) => vec![path],
            Self::Many(paths) => paths,
        }
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LibSection {
    #[serde(default)]
    path: Option<PathBuf>,
    #[serde(default)]
    prelude: Option<PathBuf>,
}
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct HostSection {
    manifest: Option<PathBuf>,
    #[serde(default)]
    manifests: Vec<PathBuf>,
    #[serde(default)]
    manifest_dirs: Vec<PathBuf>,
    #[serde(default)]
    capabilities: Vec<String>,
}
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct PermissionsSection {
    allow: Option<Vec<String>>,
    deny: Option<Vec<String>>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DependencySection {
    path: PathBuf,
    #[serde(default)]
    prelude: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UnitySection {
    bindings: Option<UnityBindingsSection>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UnityBindingsSection {
    #[serde(default)]
    assemblies: Vec<String>,
    #[serde(default, rename = "manifest_dir")]
    _manifest_dir: Option<PathBuf>,
    #[serde(default, rename = "csharp_output")]
    _csharp_output: Option<PathBuf>,
}

pub(crate) fn load_project(path: PathBuf) -> Result<ProjectBuild, ProjectError> {
    let root = path
        .parent()
        .ok_or_else(|| project_error("rils.toml has no parent directory"))?
        .to_path_buf();
    let config = read_config(&path)?;
    let project = config
        .project
        .ok_or_else(|| project_error("rils.toml is missing `[project]`"))?;
    validate_project_name(&project.name)?;
    let source_roots = source_paths(project.src)
        .into_iter()
        .map(|path| normalize_under_root(&root, &path, "script path"))
        .collect::<Result<Vec<_>, _>>()?;
    let host = resolve_host_config(
        &root,
        config.host.unwrap_or_default(),
        "host manifest",
        "host manifest directory",
    )?;
    let lib_section = config.lib;
    let lib_configured = lib_section.is_some();
    let lib_root = match lib_section.as_ref().and_then(|lib| lib.path.as_deref()) {
        Some(configured) => {
            let path = normalize_under_root(&root, configured, "library root")?;
            if !path.is_file() {
                return Err(project_error(format!(
                    "library root `{}` does not exist",
                    path.display()
                )));
            }
            Some(path)
        }
        None => files::discover_named_root(&source_roots, "lib.rils", "library root")?,
    };
    let bin_root = files::discover_named_root(&source_roots, "main.rils", "entry point")?;
    let kind = if lib_configured || lib_root.is_some() || bin_root.is_none() {
        ProjectKind::Lib
    } else {
        ProjectKind::Bin
    };
    let prelude = lib_section
        .and_then(|library| library.prelude)
        .map(|path| normalize_under_root(&root, &path, "library prelude"))
        .transpose()?;
    let std_permissions = resolve_permissions(config.permissions)?;
    let unity_binding_assemblies = config
        .unity
        .and_then(|unity| unity.bindings)
        .map_or_else(Vec::new, |bindings| bindings.assemblies);
    validate_unity_binding_assemblies(&unity_binding_assemblies)?;
    Ok(ProjectBuild {
        root: root.clone(),
        manifest_path: Some(path),
        name: project.name,
        kind,
        lib_root,
        bin_root,
        prelude,
        source_roots,
        configured_manifests: host.manifests,
        configured_manifest_dirs: host.manifest_dirs,
        required_capabilities: host.capabilities,
        std_permissions,
        unity_binding_assemblies,
        dependencies: load_dependencies(&root, config.dependencies)?,
    })
}

fn resolve_permissions(
    section: Option<PermissionsSection>,
) -> Result<crate::StdPermissions, ProjectError> {
    let Some(section) = section else {
        return Ok(crate::StdPermissions::AllowAll);
    };
    match (section.allow, section.deny) {
        (Some(_), Some(_)) => Err(project_error(
            "[permissions] cannot specify both `allow` and `deny`",
        )),
        (Some(allow), None) => crate::StdPermissions::allow(allow),
        (None, Some(deny)) => crate::StdPermissions::deny(deny),
        (None, None) => Ok(crate::StdPermissions::AllowAll),
    }
}

fn read_config(path: &Path) -> Result<ProjectConfig, ProjectError> {
    let source = fs::read_to_string(path)
        .map_err(|error| project_error(format!("failed to read `{}`: {error}", path.display())))?;
    toml::from_str(&source)
        .map_err(|error| project_error(format!("invalid `{}`: {error}", path.display())))
}

fn load_dependencies(
    root: &Path,
    configured: BTreeMap<String, DependencySection>,
) -> Result<BTreeMap<String, ProjectDependency>, ProjectError> {
    let mut dependencies = BTreeMap::new();
    for (name, dependency) in configured {
        validate_project_name(&name)?;
        let dependency_root = absolutize(&root.join(dependency.path))?;
        if !dependency_root.is_dir() {
            return Err(project_error(format!(
                "dependency `{name}` path `{}` is not a directory",
                dependency_root.display()
            )));
        }
        let metadata = read_dependency_metadata(&dependency_root)?;
        if let Some(package_name) = &metadata.package_name
            && package_name != &name
        {
            return Err(project_error(format!(
                "dependency alias `{name}` does not match package name `{}`",
                package_name
            )));
        }
        let lib_root = metadata.lib_root.ok_or_else(|| {
            project_error(format!(
                "dependency `{name}` at `{}` has no library root; create `lib.rils` or configure `[lib].path`",
                dependency_root.display()
            ))
        })?;
        let prelude = if dependency.prelude {
            find_prelude(&dependency_root, &metadata.source_roots)
        } else {
            metadata
                .prelude
                .map(|path| normalize_under_root(&dependency_root, &path, "dependency prelude"))
                .transpose()?
        };
        let source_files = files::collect_source_files(&metadata.source_roots, true)?;
        dependencies.insert(
            name.clone(),
            ProjectDependency {
                name,
                root: dependency_root,
                source_roots: metadata.source_roots,
                lib_root,
                prelude,
                source_files,
                host_manifests: metadata.host_manifests,
                required_capabilities: metadata.required_capabilities,
            },
        );
    }
    Ok(dependencies)
}

struct ResolvedHostConfig {
    manifests: Vec<PathBuf>,
    manifest_dirs: Vec<PathBuf>,
    capabilities: Vec<String>,
}

fn resolve_host_config(
    root: &Path,
    host: HostSection,
    manifest_label: &str,
    dir_label: &str,
) -> Result<ResolvedHostConfig, ProjectError> {
    let mut manifests = host.manifests;
    if let Some(manifest) = host.manifest {
        manifests.push(manifest);
    }
    let manifests = manifests
        .into_iter()
        .map(|path| normalize_under_root(root, &path, manifest_label))
        .collect::<Result<Vec<_>, _>>()?;
    let manifest_dirs = host
        .manifest_dirs
        .into_iter()
        .map(|path| normalize_under_root(root, &path, dir_label))
        .collect::<Result<Vec<_>, _>>()?;
    validate_capabilities(&host.capabilities)?;
    let mut capabilities = host.capabilities;
    capabilities.sort();
    Ok(ResolvedHostConfig {
        manifests,
        manifest_dirs,
        capabilities,
    })
}

struct DependencyMetadata {
    source_roots: Vec<PathBuf>,
    package_name: Option<String>,
    lib_root: Option<PathBuf>,
    prelude: Option<PathBuf>,
    host_manifests: Vec<PathBuf>,
    required_capabilities: Vec<String>,
}
fn read_dependency_metadata(root: &Path) -> Result<DependencyMetadata, ProjectError> {
    let path = root.join(PROJECT_FILE_NAME);
    if !path.is_file() {
        let source_roots = vec![root.to_path_buf()];
        let lib_root =
            files::discover_named_root(&source_roots, "lib.rils", "dependency library root")?;
        return Ok(DependencyMetadata {
            source_roots,
            package_name: None,
            lib_root,
            prelude: None,
            host_manifests: Vec::new(),
            required_capabilities: Vec::new(),
        });
    }
    let config = read_config(&path)?;
    let Some(project) = config.project else {
        let source_roots = vec![root.to_path_buf()];
        let lib_root =
            files::discover_named_root(&source_roots, "lib.rils", "dependency library root")?;
        return Ok(DependencyMetadata {
            source_roots,
            package_name: None,
            lib_root,
            prelude: None,
            host_manifests: Vec::new(),
            required_capabilities: Vec::new(),
        });
    };
    validate_project_name(&project.name)?;
    let source_roots = source_paths(project.src)
        .into_iter()
        .map(|path| normalize_under_root(root, &path, "dependency script path"))
        .collect::<Result<Vec<_>, _>>()?;
    let lib_root = match config.lib.as_ref().and_then(|lib| lib.path.as_deref()) {
        Some(configured) => {
            let path = normalize_under_root(root, configured, "dependency library root")?;
            if !path.is_file() {
                return Err(project_error(format!(
                    "dependency library root `{}` does not exist",
                    path.display()
                )));
            }
            Some(path)
        }
        None => files::discover_named_root(&source_roots, "lib.rils", "dependency library root")?,
    };
    let host = resolve_host_config(
        root,
        config.host.unwrap_or_default(),
        "dependency host manifest",
        "dependency host manifest directory",
    )?;
    let host_manifests =
        files::resolve_host_manifests(root, &source_roots, host.manifests, &host.manifest_dirs)?;
    Ok(DependencyMetadata {
        source_roots,
        package_name: Some(project.name),
        lib_root,
        prelude: config.lib.and_then(|library| library.prelude),
        host_manifests,
        required_capabilities: host.capabilities,
    })
}
fn source_paths(paths: SourcePaths) -> Vec<PathBuf> {
    let paths = paths.into_paths();
    if paths.is_empty() {
        vec![PathBuf::from(".")]
    } else {
        paths
    }
}
fn find_prelude(root: &Path, source_roots: &[PathBuf]) -> Option<PathBuf> {
    source_roots
        .iter()
        .map(|root| root.join("prelude.rils"))
        .chain([root.join("prelude.rils")])
        .find(|path| path.is_file())
}
pub(crate) fn validate_project_name(name: &str) -> Result<(), ProjectError> {
    if is_identifier(name) {
        Ok(())
    } else {
        Err(project_error(format!(
            "project name `{name}` must be a valid Rils identifier"
        )))
    }
}
fn validate_capabilities(capabilities: &[String]) -> Result<(), ProjectError> {
    let mut seen = HashSet::new();
    for capability in capabilities {
        if capability.is_empty() {
            return Err(project_error("host capability cannot be empty"));
        }
        if capability.len() > MAX_CAPABILITY_BYTES {
            return Err(project_error(format!(
                "host capability `{capability}` exceeds {MAX_CAPABILITY_BYTES} bytes"
            )));
        }
        if capability
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control())
        {
            return Err(project_error(format!(
                "host capability `{capability}` cannot contain whitespace or control characters"
            )));
        }
        if !seen.insert(capability) {
            return Err(project_error(format!(
                "host capability `{capability}` is configured more than once"
            )));
        }
    }
    Ok(())
}

fn validate_unity_binding_assemblies(assemblies: &[String]) -> Result<(), ProjectError> {
    let mut seen = HashSet::new();
    for assembly in assemblies {
        if assembly.is_empty()
            || assembly
                .split('.')
                .any(|segment| segment.is_empty() || !is_identifier(segment))
        {
            return Err(project_error(format!(
                "`{assembly}` is not a valid Unity assembly name"
            )));
        }
        if !seen.insert(assembly) {
            return Err(project_error(format!(
                "Unity binding assembly `{assembly}` is configured more than once"
            )));
        }
    }
    Ok(())
}
