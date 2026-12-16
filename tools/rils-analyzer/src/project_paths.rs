//! File membership is fixed between workspace discoveries. Canonicalize paths
//! here so semantic queries do not walk the filesystem for every module.
use super::*;

#[derive(Default)]
pub(super) struct ProjectPaths {
    uris: HashMap<PathBuf, String>,
    members: HashMap<String, usize>,
    roots: Vec<PathBuf>,
}

impl ProjectPaths {
    fn new(projects: &[Project]) -> Self {
        let mut paths = Self::default();
        for (index, project) in projects.iter().enumerate() {
            let root = file_uri_to_path(&path_to_file_uri(project.root())).expect("file URI");
            paths.roots.push(root);
            for path in project.all_source_files() {
                let uri = paths
                    .uris
                    .entry(path.to_path_buf())
                    .or_insert_with(|| path_to_file_uri(path));
                paths.members.entry(uri.clone()).or_insert(index);
            }
        }
        paths
    }

    pub(super) fn uri(&self, path: &Path) -> String {
        self.uris
            .get(path)
            .cloned()
            .unwrap_or_else(|| path_to_file_uri(path))
    }

    pub(super) fn capabilities(&self, _uri: &str) -> ParseCapabilities {
        ParseCapabilities::USER
    }

    fn owner(&self, uri: &str) -> Option<usize> {
        if let Some(&index) = self.members.get(uri) {
            return Some(index);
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
