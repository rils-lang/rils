use std::{collections::BTreeMap, path::PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Project {
    pub(crate) root: PathBuf,
    pub(crate) manifest_path: Option<PathBuf>,
    pub(crate) name: String,
    pub(crate) kind: ProjectKind,
    pub(crate) lib_root: Option<PathBuf>,
    pub(crate) bin_root: Option<PathBuf>,
    pub(crate) prelude: Option<PathBuf>,
    pub(crate) source_roots: Vec<PathBuf>,
    pub(crate) source_files: Vec<PathBuf>,
    pub(crate) host_manifests: Vec<PathBuf>,
    pub(crate) required_capabilities: Vec<String>,
    pub(crate) std_permissions: crate::StdPermissions,
    pub(crate) unity_binding_assemblies: Vec<String>,
    pub(crate) dependencies: BTreeMap<String, ProjectDependency>,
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

/// How the file declaring `mod <child>;` is positioned in its package's module tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParentModuleKind {
    /// Package root (`lib.rils`, `main.rils`, or a standalone entry script).
    CrateRoot,
    /// Directory module (`<dir>/mod.rils`).
    DirectoryMod,
    /// Named sibling file module (`<dir>/<name>.rils`), whose children live in `<dir>/<name>/`.
    FileMod,
}

/// Result of resolving an external `mod <name>;` declaration against the filesystem.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModuleFileLookup {
    Found(PathBuf),
    Missing { candidates: Vec<PathBuf> },
    Ambiguous { candidates: Vec<PathBuf> },
}

/// A path-based Rils library made available under a crate name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectDependency {
    pub name: String,
    pub root: PathBuf,
    pub source_roots: Vec<PathBuf>,
    /// Library crate root file (`lib.rils` or configured `[lib].path`).
    pub lib_root: PathBuf,
    pub prelude: Option<PathBuf>,
    /// All `.rils` files inside this dependency's source roots (excluding `main.rils` and `prelude.rils`).
    pub source_files: Vec<PathBuf>,
    /// Binary `.rilshm` host manifests contributed by this dependency package.
    pub host_manifests: Vec<PathBuf>,
    /// Declarative host capabilities required by this dependency package.
    /// Declaring a capability does not grant runtime authorization.
    pub required_capabilities: Vec<String>,
}
