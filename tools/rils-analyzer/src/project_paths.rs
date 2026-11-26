//! File membership is fixed between workspace discoveries. Canonicalize paths
//! here so semantic queries do not walk the filesystem for every module.
use super::*;

#[derive(Default)]
pub(super) struct ProjectPaths {
    uris: HashMap<PathBuf, String>,
    members: HashMap<String, (usize, Option<String>)>,
    roots: Vec<PathBuf>,
    language_files: HashSet<String>,
}

impl ProjectPaths {
    fn new(projects: &[Project]) -> Self {
        let mut paths = Self::default();
        for (index, project) in projects.iter().enumerate() {
            let root = file_uri_to_path(&path_to_file_uri(project.root())).expect("file URI");
            paths.roots.push(root);
            let files = project
                .modules()
                .map(|file| (file.path.as_path(), Some(file.module_path.clone())))
                .chain(project.prelude().map(|path| (path, None)));
            for (path, module) in files {
                let uri = paths
                    .uris
                    .entry(path.to_owned())
                    .or_insert_with(|| path_to_file_uri(path));
                paths.members.entry(uri.clone()).or_insert((index, module));
                if matches!(project.origin(), ProjectOrigin::Language(_)) {
                    paths.language_files.insert(uri.clone());
                }
            }
        }
        paths
    }

    pub(super) fn uri(&self, path: &Path) -> &str {
        &self.uris[path]
    }

    pub(super) fn module(&self, uri: &str) -> Option<&str> {
        self.members.get(uri)?.1.as_deref()
    }

    pub(super) fn capabilities(&self, uri: &str) -> ParseCapabilities {
        if self.language_files.contains(uri) {
            ParseCapabilities::STANDARD_LIBRARY
        } else {
            ParseCapabilities::USER
        }
    }

    fn owner(&self, uri: &str) -> Option<usize> {
        if let Some((index, _)) = self.members.get(uri) {
            return Some(*index);
        }
        // New files inherit their nearest project's host environment before a rescan.
        let path = file_uri_to_path(uri)?;
        self.roots
            .iter()
            .enumerate()
            .filter(|(_, root)| path.starts_with(root))
            .max_by_key(|(_, root)| root.components().count())
            .map(|(index, _)| index)
    }
}

impl Server {
    pub(super) fn paths(&self) -> &ProjectPaths {
        self.project_paths
            .get_or_init(|| ProjectPaths::new(&self.projects))
    }

    pub(super) fn project_for_source(&self, source: SourceId) -> Option<&Project> {
        let uri = &self.compilation.sources().source_file(source)?.name;
        self.projects.get(self.paths().owner(uri)?)
    }
}
