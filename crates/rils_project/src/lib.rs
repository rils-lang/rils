//! Project discovery and module catalog for Rils.

mod config;
mod error;
mod files;
mod paths;
mod permissions;
mod project;
mod types;

pub use error::ProjectError;
pub use files::{is_valid_module_identifier, resolve_child_module_file};
pub use permissions::{KNOWN_STD_CAPABILITIES, StdPermissions};
pub use project::Project;
pub use types::{
    LanguagePackageKind, ModuleFileLookup, ParentModuleKind, ProjectDependency, ProjectKind,
    ProjectOrigin,
};

pub const PROJECT_FILE_NAME: &str = "rils.toml";
pub const DEFAULT_HOST_MANIFEST_PATHS: &[&str] =
    &[".rils/host.rilshm", "host.rilshm", "rils-host.rilshm"];
pub const DEFAULT_HOST_MANIFEST_DIR: &str = ".rils/manifest";
