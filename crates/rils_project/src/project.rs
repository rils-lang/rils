use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use crate::{
    LanguagePackageKind, PROJECT_FILE_NAME, ProjectDependency, ProjectFile, ProjectKind,
    ProjectOrigin, config,
    error::ProjectError,
    files,
    paths::{absolutize, ancestors_within, is_identifier},
};

pub(crate) struct ProjectBuild {
    pub(crate) root: PathBuf,
    pub(crate) manifest_path: Option<PathBuf>,
    pub(crate) name: String,
    pub(crate) kind: ProjectKind,
    pub(crate) prelude: Option<PathBuf>,
    pub(crate) source_roots: Vec<PathBuf>,
    pub(crate) configured_manifests: Vec<PathBuf>,
    pub(crate) configured_manifest_dirs: Vec<PathBuf>,
    pub(crate) required_capabilities: Vec<String>,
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
            prelude: None,
            source_roots: vec![root],
            host_manifests,
            required_capabilities: Vec::new(),
            unity_binding_assemblies: Vec::new(),
            dependencies: BTreeMap::new(),
            modules: BTreeMap::new(),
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
        Self::build(ProjectBuild {
            root: root.clone(),
            manifest_path: None,
            name,
            kind: ProjectKind::Bin,
            prelude: None,
            source_roots: vec![root],
            configured_manifests: Vec::new(),
            configured_manifest_dirs: Vec::new(),
            required_capabilities: Vec::new(),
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
            prelude,
            source_roots,
            configured_manifests,
            configured_manifest_dirs,
            mut required_capabilities,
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
        let mut modules = BTreeMap::new();
        for source_root in &source_roots {
            files::collect_modules(&mut modules, source_root, "", origin)?;
        }
        for dependency in dependencies.values() {
            for source_root in &dependency.source_roots {
                files::collect_modules(&mut modules, source_root, &dependency.name, origin)?;
            }
        }
        Ok(Self {
            root,
            manifest_path,
            name,
            kind,
            prelude,
            source_roots,
            host_manifests,
            required_capabilities,
            unity_binding_assemblies,
            dependencies,
            modules,
            origin,
            language_dependencies: Vec::new(),
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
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
    pub fn modules(&self) -> impl ExactSizeIterator<Item = &ProjectFile> {
        self.modules.values()
    }
    pub fn module(&self, path: &str) -> Option<&ProjectFile> {
        self.modules.get(path)
    }
    pub fn module_for_file(&self, path: impl AsRef<Path>) -> Option<&ProjectFile> {
        let path = absolutize(path.as_ref()).ok()?;
        self.modules.values().find(|file| {
            file.path == path
                || fs::canonicalize(&file.path)
                    .ok()
                    .zip(fs::canonicalize(&path).ok())
                    .is_some_and(|(left, right)| left == right)
        })
    }
}
