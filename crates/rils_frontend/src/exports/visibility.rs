//! Resolve source visibility once against its declaring module and package.
use crate::SourceId;
use crate::ast::{Visibility, VisibilityScope};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

#[derive(Clone, Debug, Default)]
pub struct PackageScopes {
    pub(crate) sources: Arc<HashMap<SourceId, String>>,
    dependencies: Arc<HashSet<String>>,
    root_lib_package: Option<String>,
    prelude_sources: Arc<HashSet<SourceId>>,
}

impl PackageScopes {
    pub(crate) fn for_graph(graph: &crate::ModuleGraph) -> Self {
        Self {
            dependencies: Arc::new(graph.source_packages.values().cloned().collect()),
            sources: graph.source_packages.clone(),
            root_lib_package: graph.root_lib_package.clone(),
            prelude_sources: Arc::default(),
        }
    }

    pub(crate) fn set_prelude_sources(&mut self, sources: HashSet<SourceId>) {
        self.prelude_sources = Arc::new(sources);
    }

    pub(crate) fn is_prelude_source(&self, source: SourceId) -> bool {
        self.prelude_sources.contains(&source)
    }

    pub(crate) fn is_dependency(&self, name: &str) -> bool {
        self.dependencies.contains(name)
    }

    pub(crate) fn dependencies(&self) -> &HashSet<String> {
        &self.dependencies
    }

    pub(crate) fn package_for_source(&self, source: SourceId) -> Option<&str> {
        self.sources.get(&source).map(String::as_str)
    }

    /// The mounted package-root prefix for `module`: `&["dep"]` inside dependency `dep`,
    /// or `&[]` inside the main crate.
    pub(crate) fn package_root<'a>(&self, module: &'a [String]) -> &'a [String] {
        if module
            .first()
            .is_some_and(|first| self.dependencies.contains(first))
        {
            &module[..1]
        } else {
            &[]
        }
    }

    /// Package-root prefix taking a `SourceId` into account (needed for dependency `prelude.rils`,
    /// which is injected into root `""` while its source belongs to the dependency package).
    pub(crate) fn package_root_for(&self, module: &[String], source: SourceId) -> Vec<String> {
        if let Some(pkg) = self.sources.get(&source) {
            return vec![pkg.clone()];
        }
        self.package_root(module).to_vec()
    }

    /// Returns the dependency name when consumer code attempts to reference an external package
    /// through `crate::<dep>::...` instead of `<dep>::...`.
    pub(crate) fn external_package_via_crate<'a>(
        &self,
        module: &[String],
        path: &'a [String],
    ) -> Option<&'a str> {
        self.external_package_via_crate_for_source(module, SourceId::UNKNOWN, path)
    }

    pub(crate) fn can_access_root_package(&self, pkg_root: &[String], segment: &str) -> bool {
        if pkg_root.is_empty() || pkg_root.first().map(String::as_str) == Some(segment) {
            return true;
        }
        self.root_lib_package.as_deref() == pkg_root.first().map(String::as_str)
            && self.dependencies.contains(segment)
    }

    pub(crate) fn is_root_package(&self, module: &[String]) -> bool {
        let pkg_root = self.package_root(module);
        pkg_root.is_empty()
            || self.root_lib_package.as_deref() == pkg_root.first().map(String::as_str)
    }

    pub(crate) fn external_package_via_crate_for_source<'a>(
        &self,
        module: &[String],
        source: SourceId,
        path: &'a [String],
    ) -> Option<&'a str> {
        let pkg_root = self.package_root_for(module, source);
        let is_root_bin = pkg_root.is_empty();
        let is_root_lib = !is_root_bin
            && self.root_lib_package.as_deref() == pkg_root.first().map(String::as_str);
        if !is_root_bin && !is_root_lib {
            return None;
        }
        if path.first().map(String::as_str) == Some("crate")
            && let Some(dep) = path.get(1).map(String::as_str)
            && self.dependencies.contains(dep)
            && (is_root_bin || Some(dep) != self.root_lib_package.as_deref())
        {
            return Some(dep);
        }
        None
    }

    pub(crate) fn scope(
        &self,
        visibility: &Visibility,
        module: &[String],
        source: SourceId,
    ) -> Result<ExportVisibility, &'static str> {
        let package = self.sources.get(&source);
        // A dependency is mounted below its package name in the shared module graph.
        let root = usize::from(package.is_some_and(|name| module.first() == Some(name)));
        let local = &module[root..];
        let length = match visibility {
            Visibility::Public => return Ok(ExportVisibility::Public),
            Visibility::Private | Visibility::Restricted(VisibilityScope::SelfModule) => {
                local.len()
            }
            Visibility::Restricted(VisibilityScope::Crate) => 0,
            Visibility::Restricted(VisibilityScope::ParentModule) => local
                .len()
                .checked_sub(1)
                .ok_or("visibility scope goes above the package root")?,
            Visibility::Restricted(VisibilityScope::In(path)) => {
                let mut target = if path.first().is_some_and(|s| s == "crate") {
                    Vec::new()
                } else {
                    local.to_vec()
                };
                for part in path {
                    match part.as_str() {
                        "crate" | "self" => {}
                        "super" => {
                            target
                                .pop()
                                .ok_or("visibility scope goes above the package root")?;
                        }
                        _ => target.push(part.clone()),
                    }
                }
                if !local.starts_with(&target) {
                    return Err(
                        "visibility scope must name the declaring module or one of its ancestors",
                    );
                }
                target.len()
            }
        };
        if !visibility.is_explicit() && self.dependencies.is_empty() {
            return Ok(ExportVisibility::Module(module.to_vec()));
        }
        Ok(ExportVisibility::Scoped {
            path: module[..root + length].to_vec(),
            package: package.cloned(),
            dependencies: self.dependencies.clone(),
            explicit: visibility.is_explicit(),
        })
    }

    pub(crate) fn binding(
        &self,
        visibility: &Visibility,
        module: &[String],
        source: SourceId,
    ) -> ExportVisibility {
        self.scope(visibility, module, source)
            .unwrap_or(ExportVisibility::Invalid)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExportVisibility {
    Public,
    Module(Vec<String>),
    Scoped {
        path: Vec<String>,
        package: Option<String>,
        dependencies: Arc<HashSet<String>>,
        explicit: bool,
    },
    Invalid,
}

impl ExportVisibility {
    pub fn from_declaration(visibility: Visibility, module: &[String]) -> Self {
        PackageScopes::default().binding(&visibility, module, SourceId::UNKNOWN)
    }

    fn boundary(&self) -> Option<(&[String], Option<&String>)> {
        match self {
            Self::Module(path) => Some((path, None)),
            Self::Scoped { path, package, .. } => Some((path, package.as_ref())),
            _ => None,
        }
    }

    pub(crate) fn contains_module(&self, module: &[String]) -> bool {
        match self {
            Self::Public => true,
            Self::Module(path) | Self::Scoped { path, .. } => module.starts_with(path),
            Self::Invalid => false,
        }
    }

    pub fn visible_from(&self, module: &[String]) -> bool {
        match self {
            Self::Public => true,
            Self::Module(path) => module.starts_with(path),
            Self::Scoped {
                path,
                package,
                dependencies,
                ..
            } => {
                module.starts_with(path)
                    && module.first().filter(|name| dependencies.contains(*name))
                        == package.as_ref()
            }
            Self::Invalid => false,
        }
    }

    pub fn glob_visible_from(&self, module: &[String]) -> bool {
        matches!(self, Self::Public | Self::Scoped { explicit: true, .. })
            && self.visible_from(module)
    }

    pub(crate) fn permits(&self, exported: &Self) -> bool {
        matches!(self, Self::Public)
            || self.boundary().zip(exported.boundary()).is_some_and(
                |((path, package), (other, other_package))| {
                    package == other_package && other.starts_with(path)
                },
            )
    }
}
