//! Project module topology and semantic definitions.
use super::*;
use crate::ast::Stmt;
use std::collections::HashSet;
mod history;
pub(crate) use history::ModuleHistory;

impl ProjectSemanticIndex {
    pub(super) fn reconcile_modules(
        &mut self,
        history: &mut ModuleHistory,
    ) -> HashMap<ModuleId, ModuleId> {
        history.reconcile(&mut self.modules)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleData {
    pub id: ModuleId,
    pub path: String,
    pub parent: Option<ModuleId>,
    pub source: Option<SourceId>,
}

/// Stable module identities and parent relationships for one project session.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModuleGraph {
    pub(crate) source_packages: std::sync::Arc<HashMap<SourceId, String>>,
    pub(crate) root_lib_package: Option<String>,
    modules: BTreeMap<ModuleId, ModuleData>,
    next: u32,
    by_path: HashMap<String, ModuleId>,
    by_source: HashMap<SourceId, ModuleId>,
}

/// Module identities shared by every consumer of one project's sources.
///
/// File discovery remains outside the frontend. Callers register the module
/// paths and stable source identities supplied by their project loader, then
/// use this index for path resolution instead of rebuilding string maps.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectSemanticIndex {
    modules: ModuleGraph,
    definitions: HashMap<DefId, DefinitionData>,
    entry_source: Option<SourceId>,
    dependencies: Vec<ProjectId>,
}

impl ProjectSemanticIndex {
    pub fn register_dependency_source(&mut self, source: SourceId, dependency: &str) {
        std::sync::Arc::make_mut(&mut self.modules.source_packages)
            .insert(source, dependency.to_owned());
    }

    /// Marks `package` as the root project's own library target mounted alongside `main.rils`
    /// in a dual-target project, so its `lib.rils` tree can access the project's `[dependencies]`.
    pub fn set_root_lib_package(&mut self, package: &str) {
        self.modules.root_lib_package = Some(package.to_owned());
    }

    pub fn register(&mut self, path: &str, source: SourceId) -> ModuleId {
        self.modules.register(path, source)
    }

    pub fn module(&self, source: SourceId) -> Option<&ModuleData> {
        self.modules.module_for_source(source)
    }

    pub fn resolve(&self, source: SourceId, qualifier: &str) -> Option<&ModuleData> {
        let current = self.module(source)?;
        self.modules.resolve(current.id, qualifier)
    }

    pub fn children(&self, module: ModuleId) -> impl Iterator<Item = &ModuleData> {
        self.modules.children(module)
    }

    pub fn modules(&self) -> impl ExactSizeIterator<Item = &ModuleData> {
        self.modules.modules()
    }

    pub fn module_graph(&self) -> &ModuleGraph {
        &self.modules
    }

    pub fn index_def_map(&mut self, def_map: &DefMap) {
        self.definitions.extend(
            def_map
                .definitions()
                .map(|definition| (definition.id, definition.clone())),
        );
    }

    pub(crate) fn replace_def_map(&mut self, def_map: &DefMap) {
        self.definitions.clear();
        self.index_def_map(def_map);
    }

    pub fn definition(&self, id: DefId) -> Option<&DefinitionData> {
        self.definitions.get(&id)
    }

    pub fn set_entry_source(&mut self, source: SourceId) {
        self.entry_source = Some(source);
    }

    pub fn entry_source(&self) -> Option<SourceId> {
        self.entry_source
    }

    pub fn add_dependency(&mut self, dependency: ProjectId) {
        if !self.dependencies.contains(&dependency) {
            self.dependencies.push(dependency);
        }
    }

    pub fn dependencies(&self) -> impl ExactSizeIterator<Item = ProjectId> + '_ {
        self.dependencies.iter().copied()
    }
}

impl ProjectSyntax {
    /// Visit dependencies of top-level imports before their consumers. A cycle
    /// uses the declarations already linked by both execution backends.
    pub fn modules_in_initialization_order(
        &self,
        graph: &ModuleGraph,
    ) -> Vec<(ModuleId, &Program)> {
        let mut visited = HashSet::new();
        let mut order = Vec::with_capacity(self.modules().len());
        for (module, program) in self.modules() {
            let mut stack = vec![(module, program, false)];
            while let Some((module, program, expanded)) = stack.pop() {
                if expanded {
                    order.push((module, program));
                    continue;
                }
                if !visited.insert(module) {
                    continue;
                }
                stack.push((module, program, true));
                for statement in program.statements.iter().rev() {
                    let Stmt::Use { imports, .. } = statement else {
                        continue;
                    };
                    for import in imports.iter().rev() {
                        let dependency = (1..=import.path.len())
                            .rev()
                            .find_map(|len| graph.resolve(module, &import.path[..len].join("::")));
                        if let Some(dependency) = dependency
                            && let Some(body) = self.module(dependency.id)
                        {
                            stack.push((dependency.id, body, false));
                        }
                    }
                }
            }
        }
        order
    }
}

impl ModuleGraph {
    pub fn register(&mut self, path: &str, source: SourceId) -> ModuleId {
        let root = self.ensure_root();
        let mut parent = Some(root);
        let mut current = String::new();
        for segment in path.split("::").filter(|segment| !segment.is_empty()) {
            if !current.is_empty() {
                current.push_str("::");
            }
            current.push_str(segment);
            let id = if let Some(id) = self.by_path.get(&current).copied() {
                id
            } else {
                let id = self.next_id();
                self.by_path.insert(current.clone(), id);
                self.modules.insert(
                    id,
                    ModuleData {
                        id,
                        path: current.clone(),
                        parent,
                        source: None,
                    },
                );
                id
            };
            parent = Some(id);
        }
        let id = if current.is_empty() {
            root
        } else {
            parent.expect("non-empty module has a final segment")
        };
        if let Some(previous) = self
            .modules
            .get_mut(&id)
            .expect("registered module")
            .source
            .replace(source)
        {
            self.by_source.remove(&previous);
        }
        if let Some(previous) = self.by_source.insert(source, id) {
            assert_eq!(previous, id, "source registered for multiple modules");
        }
        id
    }

    pub fn module(&self, id: ModuleId) -> Option<&ModuleData> {
        self.modules.get(&id)
    }

    pub fn module_by_path(&self, path: &str) -> Option<&ModuleData> {
        self.by_path.get(path).and_then(|id| self.module(*id))
    }

    pub fn module_for_source(&self, source: SourceId) -> Option<&ModuleData> {
        self.by_source.get(&source).and_then(|id| self.module(*id))
    }

    pub fn package_name(&self, module: ModuleId) -> Option<&str> {
        let data = self.module(module)?;
        if let Some(source) = data.source
            && let Some(pkg) = self.source_packages.get(&source)
        {
            return Some(pkg.as_str());
        }
        let first = data.path.split("::").next().filter(|s| !s.is_empty())?;
        self.source_packages
            .values()
            .find(|pkg| pkg.as_str() == first)
            .map(String::as_str)
    }

    pub fn package_root(&self, module: ModuleId) -> Vec<String> {
        self.package_name(module)
            .map(|pkg| vec![pkg.to_owned()])
            .unwrap_or_default()
    }

    pub fn is_dependency_package(&self, name: &str) -> bool {
        self.source_packages.values().any(|pkg| pkg == name)
    }

    pub fn root_lib_package(&self) -> Option<&str> {
        self.root_lib_package.as_deref()
    }

    pub fn can_access_package(&self, pkg_root: &[String], target: &str) -> bool {
        if pkg_root.is_empty() || pkg_root.first().map(String::as_str) == Some(target) {
            return true;
        }
        self.root_lib_package.as_deref() == pkg_root.first().map(String::as_str)
            && self.is_dependency_package(target)
    }

    pub fn resolve(&self, current: ModuleId, qualifier: &str) -> Option<&ModuleData> {
        let mut segments = qualifier.split("::").filter(|segment| !segment.is_empty());
        let first = segments.next()?;
        let pkg_root = self.package_root(current);
        let mut resolved = match first {
            "crate" => pkg_root.clone(),
            "self" => module_path_segments(&self.module(current)?.path),
            "super" => {
                let mut path = module_path_segments(&self.module(current)?.path);
                if path.len() <= pkg_root.len() {
                    return None;
                }
                path.pop()?;
                path
            }
            name => {
                if !pkg_root.is_empty() && pkg_root.first().map(String::as_str) != Some(name) {
                    let mut local = pkg_root.clone();
                    local.push(name.to_owned());
                    let rest: Vec<String> = segments.clone().map(str::to_owned).collect();
                    let mut full = local;
                    for segment in rest {
                        match segment.as_str() {
                            "crate" => full = pkg_root.clone(),
                            "self" => {}
                            "super" => {
                                if full.len() <= pkg_root.len() {
                                    return None;
                                }
                                full.pop()?;
                            }
                            part => full.push(part.to_owned()),
                        }
                    }
                    if let Some(found) = self.module_by_path(&full.join("::")) {
                        return Some(found);
                    }
                    if !self.can_access_package(&pkg_root, name) {
                        return None;
                    }
                }
                vec![name.to_owned()]
            }
        };
        for segment in segments {
            match segment {
                "crate" => resolved = pkg_root.clone(),
                "self" => {}
                "super" => {
                    if resolved.len() <= pkg_root.len() {
                        return None;
                    }
                    resolved.pop()?;
                }
                name => {
                    if pkg_root.is_empty()
                        && resolved.is_empty()
                        && self.is_dependency_package(name)
                    {
                        return None;
                    }
                    resolved.push(name.to_owned());
                }
            }
        }
        self.module_by_path(&resolved.join("::"))
    }

    pub fn children(&self, parent: ModuleId) -> impl Iterator<Item = &ModuleData> {
        self.modules
            .values()
            .filter(move |module| module.parent == Some(parent))
    }

    pub fn modules(&self) -> impl ExactSizeIterator<Item = &ModuleData> {
        self.modules.values()
    }

    fn next_id(&mut self) -> ModuleId {
        let id = ModuleId::new(self.next);
        self.next = self.next.checked_add(1).expect("module ID overflow");
        id
    }

    fn ensure_root(&mut self) -> ModuleId {
        if let Some(id) = self.by_path.get("").copied() {
            return id;
        }
        let id = self.next_id();
        self.by_path.insert(String::new(), id);
        self.modules.insert(
            id,
            ModuleData {
                id,
                path: String::new(),
                parent: None,
                source: None,
            },
        );
        id
    }
}

fn module_path_segments(path: &str) -> Vec<String> {
    path.split("::")
        .filter(|segment| !segment.is_empty())
        .map(str::to_owned)
        .collect()
}
