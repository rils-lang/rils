use std::{collections::BTreeMap, path::PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Project {
    pub(crate) root: PathBuf,
    pub(crate) manifest_path: Option<PathBuf>,
    pub(crate) name: String,
    pub(crate) kind: ProjectKind,
    pub(crate) prelude: Option<PathBuf>,
    pub(crate) source_roots: Vec<PathBuf>,
    pub(crate) host_manifests: Vec<PathBuf>,
    pub(crate) required_capabilities: Vec<String>,
    pub(crate) unity_binding_assemblies: Vec<String>,
    pub(crate) dependencies: BTreeMap<String, ProjectDependency>,
    pub(crate) modules: BTreeMap<String, ProjectFile>,
    pub(crate) origin: ProjectOrigin,
    pub(crate) language_dependencies: Vec<LanguagePackageKind>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectOrigin {
    Workspace,
    Dependency,
    Language(LanguagePackageKind),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LanguagePackageKind {
    StandardLibrary,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectKind {
    Bin,
    Lib,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectFile {
    pub path: PathBuf,
    pub module_path: String,
    /// The path dependency that contributed this file, if any.
    pub dependency: Option<String>,
}

/// A path-based Rils library made available under a crate name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectDependency {
    pub name: String,
    pub root: PathBuf,
    pub source_roots: Vec<PathBuf>,
    pub prelude: Option<PathBuf>,
    /// Binary `.rilshm` host manifests contributed by this dependency package.
    pub host_manifests: Vec<PathBuf>,
    /// Declarative host capabilities required by this dependency package.
    /// Declaring a capability does not grant runtime authorization.
    pub required_capabilities: Vec<String>,
}
