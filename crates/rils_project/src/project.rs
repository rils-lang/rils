use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use crate::{
    LanguagePackageKind, PROJECT_FILE_NAME, ProjectDependency, ProjectKind, ProjectOrigin, config,
    error::ProjectError,
    files,
    paths::{absolutize, ancestors_within, is_identifier, normalize_path},
};

pub(crate) struct ProjectBuild {
    pub(crate) root: PathBuf,
    pub(crate) manifest_path: Option<PathBuf>,
    pub(crate) name: String,
    pub(crate) kind: ProjectKind,
    pub(crate) lib_root: Option<PathBuf>,
    pub(crate) bin_root: Option<PathBuf>,
    pub(crate) prelude: Option<PathBuf>,
    pub(crate) source_roots: Vec<PathBuf>,
    pub(crate) configured_manifests: Vec<PathBuf>,
    pub(crate) configured_manifest_dirs: Vec<PathBuf>,
    pub(crate) required_capabilities: Vec<String>,
    pub(crate) std_permissions: crate::StdPermissions,
    pub(crate) unity_binding_assemblies: Vec<String>,
    pub(crate) dependencies: BTreeMap<String, ProjectDependency>,
}

pub use crate::types::Project;

impl Project {
    pub fn discover_manifest_directory(
        path: impl AsRef<Path>,
    ) -> Result<Vec<PathBuf>, ProjectError> {
        files::collect_manifest_files(&absolutize(path.as_ref())?)
    }

    pub fn discover(
        path: impl AsRef<Path>,
        workspace_root: Option<&Path>,
    ) -> Result<Self, ProjectError> {
        let path = absolutize(path.as_ref())?;
        if let Some(project) = Self::discover_configured(&path, workspace_root)? {
            return Ok(project);
        }
        let start = if path.is_dir() {
            path.clone()
        } else {
            path.parent()
                .unwrap_or_else(|| Path::new("."))
                .to_path_buf()
        };
        let root = workspace_root
            .filter(|root| path.starts_with(root))
            .map(absolutize)
            .transpose()?
            .unwrap_or_else(|| {
                if path.is_file() && path.file_name().is_some_and(|name| name == "mod.rils") {
                    start.parent().unwrap_or(&start).to_path_buf()
                } else {
                    start
                }
            });
        Self::from_root(root)
    }

    pub fn discover_configured(
        path: impl AsRef<Path>,
        workspace_root: Option<&Path>,
    ) -> Result<Option<Self>, ProjectError> {
        let path = absolutize(path.as_ref())?;
        let start = if path.is_dir() {
            path
        } else {
            path.parent()
                .unwrap_or_else(|| Path::new("."))
                .to_path_buf()
        };
        ancestors_within(&start, workspace_root)
            .map(|directory| directory.join(PROJECT_FILE_NAME))
            .find(|candidate| candidate.is_file())
            .map(Self::from_file)
            .transpose()
    }

    pub fn for_legacy_entry(path: impl AsRef<Path>) -> Result<Self, ProjectError> {
        let root = absolutize(path.as_ref())?;
        let root = if root.is_dir() {
            root
        } else {
            root.parent()
                .unwrap_or_else(|| Path::new("."))
                .to_path_buf()
        };
        let name = root
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| is_identifier(name))
            .unwrap_or("project")
            .to_owned();
        let host_manifests =
            files::discover_default_host_manifests(&root, std::slice::from_ref(&root))?;
        Ok(Self {
            root: root.clone(),
            manifest_path: None,
            name,
            kind: ProjectKind::Bin,
            lib_root: None,
            bin_root: None,
            prelude: None,
            source_roots: vec![root],
            source_files: Vec::new(),
            host_manifests,
            required_capabilities: Vec::new(),
            std_permissions: crate::StdPermissions::AllowAll,
            unity_binding_assemblies: Vec::new(),
            dependencies: BTreeMap::new(),
            origin: ProjectOrigin::Workspace,
            language_dependencies: Vec::new(),
        })
    }

    pub fn from_file(path: impl AsRef<Path>) -> Result<Self, ProjectError> {
        Self::build(config::load_project(absolutize(path.as_ref())?)?)
    }

    pub fn from_root(path: impl AsRef<Path>) -> Result<Self, ProjectError> {
        let root = absolutize(path.as_ref())?;
        let name = root
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| is_identifier(name))
            .unwrap_or("project")
            .to_owned();
        let source_roots = vec![root.clone()];
        let lib_root = files::discover_named_root(&source_roots, "lib.rils", "library root")?;
        let bin_root = files::discover_named_root(&source_roots, "main.rils", "entry point")?;
        let kind = if lib_root.is_some() || bin_root.is_none() {
            ProjectKind::Lib
        } else {
            ProjectKind::Bin
        };
        Self::build(ProjectBuild {
            root,
            manifest_path: None,
            name,
            kind,
            lib_root,
            bin_root,
            prelude: None,
            source_roots,
            configured_manifests: Vec::new(),
            configured_manifest_dirs: Vec::new(),
            required_capabilities: Vec::new(),
            std_permissions: crate::StdPermissions::AllowAll,
            unity_binding_assemblies: Vec::new(),
            dependencies: BTreeMap::new(),
        })
    }

    /// Load a trusted language package. The origin is supplied by the caller
    /// (for example the analyzer's sysroot loader), never by manifest data.
    pub fn from_language_package(
        path: impl AsRef<Path>,
        kind: LanguagePackageKind,
    ) -> Result<Self, ProjectError> {
        Self::build_with_origin(
            config::load_project(absolutize(path.as_ref())?)?,
            ProjectOrigin::Language(kind),
        )
    }

    fn build(input: ProjectBuild) -> Result<Self, ProjectError> {
        Self::build_with_origin(input, ProjectOrigin::Workspace)
    }

    fn build_with_origin(input: ProjectBuild, origin: ProjectOrigin) -> Result<Self, ProjectError> {
        let ProjectBuild {
            root,
            manifest_path,
            name,
            kind,
            lib_root,
            bin_root,
            prelude,
            source_roots,
            configured_manifests,
            configured_manifest_dirs,
            mut required_capabilities,
            std_permissions,
            unity_binding_assemblies,
            dependencies,
        } = input;
        let mut host_manifests = files::resolve_host_manifests(
            &root,
            &source_roots,
            configured_manifests,
            &configured_manifest_dirs,
        )?;
        for dependency in dependencies.values() {
            host_manifests.extend(dependency.host_manifests.iter().cloned());
            required_capabilities.extend(dependency.required_capabilities.iter().cloned());
        }
        host_manifests.sort();
        host_manifests.dedup();
        required_capabilities.sort();
        required_capabilities.dedup();
        let mut source_files = files::collect_source_files(&source_roots, false)?;
        if let Some(lib_root) = &lib_root {
            let normalized = normalize_path(lib_root);
            if !source_files.contains(&normalized) {
                source_files.push(normalized);
                source_files.sort();
            }
        }
        Ok(Self {
            root,
            manifest_path,
            name,
            kind,
            lib_root,
            bin_root,
            prelude,
            source_roots,
            source_files,
            host_manifests,
            required_capabilities,
            std_permissions,
            unity_binding_assemblies,
            dependencies,
            origin,
            language_dependencies: Vec::new(),
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn std_permissions(&self) -> &crate::StdPermissions {
        &self.std_permissions
    }
    pub fn manifest_path(&self) -> Option<&Path> {
        self.manifest_path.as_deref()
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn kind(&self) -> ProjectKind {
        self.kind
    }
    pub fn origin(&self) -> ProjectOrigin {
        self.origin
    }
    pub fn lib_root(&self) -> Option<&Path> {
        self.lib_root.as_deref()
    }
    pub fn bin_root(&self) -> Option<&Path> {
        self.bin_root.as_deref()
    }
    pub fn has_lib(&self) -> bool {
        self.lib_root.is_some()
    }
    pub fn has_bin(&self) -> bool {
        self.bin_root.is_some()
    }
    pub fn add_language_dependency(&mut self, dependency: LanguagePackageKind) {
        if !self.language_dependencies.contains(&dependency) {
            self.language_dependencies.push(dependency);
        }
    }
    pub fn language_dependencies(&self) -> impl ExactSizeIterator<Item = LanguagePackageKind> + '_ {
        self.language_dependencies.iter().copied()
    }
    pub fn requires_entry(&self) -> bool {
        self.kind == ProjectKind::Bin
    }
    pub fn prelude(&self) -> Option<&Path> {
        self.prelude.as_deref()
    }
    pub fn source_roots(&self) -> &[PathBuf] {
        &self.source_roots
    }
    pub fn source_files(&self) -> &[PathBuf] {
        &self.source_files
    }
    /// Every `.rils` source file owned by this project or its direct path dependencies
    /// (excluding dependency `main.rils` files).
    pub fn all_source_files(&self) -> impl Iterator<Item = &Path> {
        self.source_files
            .iter()
            .map(PathBuf::as_path)
            .chain(self.prelude.as_deref())
            .chain(self.dependencies.values().flat_map(|dep| {
                dep.source_files
                    .iter()
                    .map(PathBuf::as_path)
                    .chain(std::iter::once(dep.lib_root.as_path()))
                    .chain(dep.prelude.as_deref())
            }))
    }
    pub fn contains_source_file(&self, path: impl AsRef<Path>) -> bool {
        let Ok(path) = absolutize(path.as_ref()) else {
            return false;
        };
        let canonical = fs::canonicalize(&path).ok();
        let matches_path = |candidate: &Path| {
            candidate == path
                || canonical
                    .as_ref()
                    .zip(fs::canonicalize(candidate).ok())
                    .is_some_and(|(left, right)| left == &right)
        };
        if self.lib_root.as_deref().is_some_and(&matches_path)
            || self.bin_root.as_deref().is_some_and(&matches_path)
            || self.prelude.as_deref().is_some_and(&matches_path)
            || self.source_files.iter().any(|file| matches_path(file))
            || (path.extension().is_some_and(|ext| ext == "rils")
                && self.source_roots.iter().any(|root| {
                    path.starts_with(root) && !has_nested_manifest_between(root, &path)
                }))
        {
            return true;
        }
        self.dependencies.values().any(|dep| {
            matches_path(&dep.lib_root)
                || dep.prelude.as_deref().is_some_and(&matches_path)
                || dep.source_files.iter().any(|file| matches_path(file))
        })
    }
    pub fn host_manifest(&self) -> Option<&Path> {
        (self.host_manifests.len() == 1).then(|| self.host_manifests[0].as_path())
    }
    pub fn host_manifests(&self) -> &[PathBuf] {
        &self.host_manifests
    }
    /// Declarative host capabilities required by this project and its dependencies.
    /// Declaring a capability does not grant runtime authorization.
    pub fn required_capabilities(&self) -> &[String] {
        &self.required_capabilities
    }
    pub fn unity_binding_assemblies(&self) -> &[String] {
        &self.unity_binding_assemblies
    }
    pub fn dependencies(&self) -> impl ExactSizeIterator<Item = &ProjectDependency> {
        self.dependencies.values()
    }
    pub fn dependency(&self, name: &str) -> Option<&ProjectDependency> {
        self.dependencies.get(name)
    }
}

fn has_nested_manifest_between(root: &Path, path: &Path) -> bool {
    let mut current = path.parent();
    while let Some(dir) = current {
        if dir == root {
            break;
        }
        if dir.join(PROJECT_FILE_NAME).is_file() {
            return true;
        }
        current = dir.parent();
    }
    false
}
