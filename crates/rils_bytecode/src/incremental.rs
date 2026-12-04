//! Incremental bytecode compilation session and persistent cache support.
//!
//! Combines three layers of reuse while guaranteeing identical verified output to cold compiles:
//! 1. **Tier 1 Artifact Cache** (in-memory & optional `--cache-dir` disk): content-addressed
//!    `.rilsbc`/`.rilslib` lookup over all project inputs and host contracts (zero parsing/analysis).
//! 2. **Persistent Frontend Session** (`ProjectSources` + `SourceDatabase` + `ModuleCache`):
//!    skips re-lexing, re-parsing, and re-analyzing unchanged modules on single-file edits.
//! 3. **Tier 2 Per-Function MIR Cache** (`FunctionUnitCache`): skips HIR and MIR lowering for
//!    every unchanged non-generic function when the project's public interface is unchanged.

mod artifact_cache;
mod fingerprint;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use rils_compiler::{Fingerprint128, FunctionUnitCache};
use rils_driver::ProjectSources;
use rils_project::{Project, ProjectKind};

use crate::{
    BytecodeModule, CompileError, HostContract, RilsLibrary, compile::load_project_host, image,
    macros::STANDARD_NATIVE_MACROS, source::Span,
};

use artifact_cache::ArtifactDiskCache;
use fingerprint::{BuildTargetKind, canonical_key, compute_project_fingerprint};

/// Cache resolution outcome for an incremental build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IncrementalCacheStatus {
    /// Whole verified bytecode artifact matched the exact input fingerprint (zero compilation).
    ArtifactHit,
    /// Reused cached modules and/or compiled function units for unchanged parts of the project.
    IncrementalHit,
    /// Cold build or interface change requiring full lowering.
    FullRebuild,
}

/// Diagnostic and performance metrics from an incremental compilation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IncrementalBuildStats {
    pub status: Option<IncrementalCacheStatus>,
    pub total_files: usize,
    pub reparsed_files: usize,
    pub total_functions: usize,
    pub reused_functions: usize,
    pub recompiled_functions: usize,
    pub input_files: Vec<PathBuf>,
}

/// Output of an incremental bytecode file/project compilation.
pub struct IncrementalBuildOutput {
    pub module: BytecodeModule,
    pub stats: IncrementalBuildStats,
}

/// Output of an incremental `.rilslib` library compilation.
pub struct IncrementalLibraryOutput {
    pub library: RilsLibrary,
    pub stats: IncrementalBuildStats,
}

/// Reusable incremental compiler session for CLI tools, Rust hosts, and editor/engine pipelines.
pub struct IncrementalCompiler {
    cache_dir: Option<PathBuf>,
    sources_by_project: HashMap<PathBuf, ProjectSources>,
    unit_caches: HashMap<PathBuf, FunctionUnitCache>,
    memory_modules: HashMap<u128, BytecodeModule>,
    memory_libraries: HashMap<u128, RilsLibrary>,
}

impl Default for IncrementalCompiler {
    fn default() -> Self {
        Self::new()
    }
}

impl IncrementalCompiler {
    /// Creates an in-memory incremental compilation session without disk persistence.
    pub fn new() -> Self {
        Self {
            cache_dir: None,
            sources_by_project: HashMap::new(),
            unit_caches: HashMap::new(),
            memory_modules: HashMap::new(),
            memory_libraries: HashMap::new(),
        }
    }

    /// Creates an incremental compilation session backed by persistent disk cache `cache_dir`.
    pub fn with_cache_dir(cache_dir: impl Into<PathBuf>) -> Self {
        Self {
            cache_dir: Some(cache_dir.into()),
            sources_by_project: HashMap::new(),
            unit_caches: HashMap::new(),
            memory_modules: HashMap::new(),
            memory_libraries: HashMap::new(),
        }
    }

    /// Returns the configured persistent disk cache directory, if any.
    pub fn cache_dir(&self) -> Option<&Path> {
        self.cache_dir.as_deref()
    }

    /// Clears all in-memory session, parse, frontend, and MIR caches (leaving disk cache intact).
    pub fn clear_memory_cache(&mut self) {
        self.sources_by_project.clear();
        self.unit_caches.clear();
        self.memory_modules.clear();
        self.memory_libraries.clear();
    }

    /// Compiles a Rils source file or `rils.toml` project incrementally using its configured host
    /// manifests.
    pub fn compile_file(
        &mut self,
        path: impl AsRef<Path>,
    ) -> Result<IncrementalBuildOutput, CompileError> {
        let path = path.as_ref();
        let project = rils_driver::discover_entry_project(path)
            .map_err(|error| CompileError::new(error.to_string(), Span::default()))?;
        let host = load_project_host(&project)?;
        self.compile_project_target(path, &project, &host, BuildTargetKind::File)
    }

    /// Compiles a Rils source file or `rils.toml` project incrementally with an explicit host
    /// contract.
    pub fn compile_file_with_host(
        &mut self,
        path: impl AsRef<Path>,
        host: &HostContract,
    ) -> Result<IncrementalBuildOutput, CompileError> {
        let path = path.as_ref();
        let project = rils_driver::discover_entry_project(path)
            .map_err(|error| CompileError::new(error.to_string(), Span::default()))?;
        self.compile_project_target(path, &project, host, BuildTargetKind::File)
    }

    /// Compiles a configured library project incrementally into a verified `.rilslib` artifact.
    pub fn compile_library(
        &mut self,
        path: impl AsRef<Path>,
    ) -> Result<IncrementalLibraryOutput, CompileError> {
        let path = path.as_ref();
        let project = if path.is_file() && path.file_name().is_some_and(|name| name == "rils.toml")
        {
            Project::from_file(path)
        } else {
            Project::discover(path, None)
        }
        .map_err(|error| CompileError::new(error.to_string(), Span::default()))?;
        if project.kind() != ProjectKind::Lib {
            return Err(CompileError::new(
                format!(
                    "project `{}` is executable; only library projects can produce .rilslib artifacts",
                    project.name()
                ),
                Span::default(),
            ));
        }
        let requested_source = path.is_file()
            && path
                .extension()
                .is_some_and(|extension| extension == "rils");
        let entry = if requested_source {
            path.to_path_buf()
        } else if let Some(prelude) = project.prelude() {
            prelude.to_path_buf()
        } else {
            project
                .modules()
                .find(|file| {
                    project
                        .source_roots()
                        .iter()
                        .any(|root| file.path.starts_with(root))
                })
                .map(|file| file.path.clone())
                .ok_or_else(|| {
                    CompileError::new(
                        format!("library project `{}` contains no modules", project.name()),
                        Span::default(),
                    )
                })?
        };
        let host = load_project_host(&project)?;
        let target = if requested_source {
            BuildTargetKind::LibraryFile
        } else {
            BuildTargetKind::LibraryProject
        };

        // Tier 1 library cache lookup.
        let fp = compute_project_fingerprint(&entry, &project, &host, target)?;
        if let Some(library) = self.memory_libraries.get(&fp.digest) {
            return Ok(IncrementalLibraryOutput {
                library: library.clone(),
                stats: IncrementalBuildStats {
                    status: Some(IncrementalCacheStatus::ArtifactHit),
                    total_files: fp.input_files.len(),
                    input_files: fp.input_files,
                    ..Default::default()
                },
            });
        }
        if let Some(disk) = self.disk_cache()
            && let Some(library) = disk.load_library(fp.digest)
        {
            self.memory_libraries.insert(fp.digest, library.clone());
            return Ok(IncrementalLibraryOutput {
                library,
                stats: IncrementalBuildStats {
                    status: Some(IncrementalCacheStatus::ArtifactHit),
                    total_files: fp.input_files.len(),
                    input_files: fp.input_files,
                    ..Default::default()
                },
            });
        }

        let output = self.compile_project_target(&entry, &project, &host, target)?;
        let library = RilsLibrary::new(project.name(), output.module)
            .map_err(|error| CompileError::new(error.to_string(), Span::default()))?;
        if let Some(disk) = self.disk_cache() {
            disk.store_library(fp.digest, &library);
        }
        self.memory_libraries.insert(fp.digest, library.clone());
        Ok(IncrementalLibraryOutput {
            library,
            stats: output.stats,
        })
    }

    fn disk_cache(&self) -> Option<ArtifactDiskCache> {
        self.cache_dir.as_deref().map(ArtifactDiskCache::new)
    }

    fn compile_project_target(
        &mut self,
        path: &Path,
        project: &Project,
        host: &HostContract,
        target: BuildTargetKind,
    ) -> Result<IncrementalBuildOutput, CompileError> {
        // Tier 1: whole-artifact content-addressed cache lookup.
        let fp = compute_project_fingerprint(path, project, host, target)?;
        if let Some(module) = self.memory_modules.get(&fp.digest) {
            return Ok(IncrementalBuildOutput {
                module: module.clone(),
                stats: IncrementalBuildStats {
                    status: Some(IncrementalCacheStatus::ArtifactHit),
                    total_files: fp.input_files.len(),
                    input_files: fp.input_files,
                    ..Default::default()
                },
            });
        }
        if let Some(disk) = self.disk_cache()
            && let Some(module) = disk.load_module(fp.digest)
        {
            self.memory_modules.insert(fp.digest, module.clone());
            return Ok(IncrementalBuildOutput {
                module,
                stats: IncrementalBuildStats {
                    status: Some(IncrementalCacheStatus::ArtifactHit),
                    total_files: fp.input_files.len(),
                    input_files: fp.input_files,
                    ..Default::default()
                },
            });
        }

        let project_key = project_session_key(path, project, target);
        let mir_cache_digest = project_mir_cache_digest(&project_key);
        let had_existing_session = self.sources_by_project.contains_key(&project_key);
        let disk = self.disk_cache();
        let sources = self
            .sources_by_project
            .entry(project_key.clone())
            .or_default();
        let unit_cache = self.unit_caches.entry(project_key).or_insert_with(|| {
            disk.as_ref()
                .and_then(|d| d.load_mir_cache(mir_cache_digest))
                .unwrap_or_default()
        });

        let result = (|| {
            let sync_report = rils_driver::sync_file_modules(
                path,
                project,
                STANDARD_NATIVE_MACROS,
                sources,
                target == BuildTargetKind::File,
                true,
            )
            .map_err(|error| CompileError::new(error.to_string(), error.span()))?;

            if target == BuildTargetKind::LibraryFile && sync_report.entry_is_script {
                return Err(CompileError::new(
                    "a script cannot be compiled as a library",
                    sync_report.entry_first_span.unwrap_or_default(),
                ));
            }
            let executable = sync_report.executable;

            if target == BuildTargetKind::LibraryProject
                && let Some(syntax) = sources.session().project_syntax(sources.project_id())
                && syntax.modules().len() == 0
                && project.prelude().is_none()
            {
                return Err(CompileError::new(
                    "library project contains only scripts",
                    sources
                        .source_id(path)
                        .map_or_else(Span::default, |id| Span::in_source(id, 0, 0)),
                ));
            }

            sources.analyze_project(host);
            let project_id = sources.project_id();
            let (mut module, lower_stats) =
                image::compile_program_with_host_and_session_incremental(
                    host,
                    sources.session_mut(),
                    project_id,
                    Some(unit_cache),
                )?;
            module.executable = executable;

            let status = if lower_stats.reused_functions > 0
                || (had_existing_session && sync_report.reparsed_files < sync_report.total_files)
            {
                IncrementalCacheStatus::IncrementalHit
            } else {
                IncrementalCacheStatus::FullRebuild
            };

            Ok((
                module,
                IncrementalBuildStats {
                    status: Some(status),
                    total_files: sync_report.total_files,
                    reparsed_files: sync_report.reparsed_files,
                    total_functions: lower_stats.total_non_generic_functions,
                    reused_functions: lower_stats.reused_functions,
                    recompiled_functions: lower_stats.recompiled_functions,
                    input_files: fp.input_files.clone(),
                },
            ))
        })();

        let (module, stats) = result.map_err(|error| locate_compile_error(error, sources))?;

        if let Some(disk) = disk {
            disk.store_module(fp.digest, &module);
            if !unit_cache.is_empty() && stats.recompiled_functions > 0 {
                disk.store_mir_cache(mir_cache_digest, unit_cache);
            }
        }
        self.memory_modules.insert(fp.digest, module.clone());
        Ok(IncrementalBuildOutput { module, stats })
    }
}

/// Convenience wrapper for one-shot disk-cached file/project compilation.
pub fn compile_file_cached(
    path: impl AsRef<Path>,
    cache_dir: impl AsRef<Path>,
) -> Result<IncrementalBuildOutput, CompileError> {
    IncrementalCompiler::with_cache_dir(cache_dir.as_ref()).compile_file(path)
}

/// Convenience wrapper for one-shot disk-cached `.rilslib` library compilation.
pub fn compile_library_cached(
    path: impl AsRef<Path>,
    cache_dir: impl AsRef<Path>,
) -> Result<IncrementalLibraryOutput, CompileError> {
    IncrementalCompiler::with_cache_dir(cache_dir.as_ref()).compile_library(path)
}

fn project_mir_cache_digest(project_key: &Path) -> u128 {
    let mut h = Fingerprint128::new();
    h.write_str(&project_key.to_string_lossy());
    h.finish()
}

fn project_session_key(path: &Path, project: &Project, target: BuildTargetKind) -> PathBuf {
    let mut base = project
        .manifest_path()
        .map(canonical_key)
        .unwrap_or_else(|| canonical_key(path));
    if target != BuildTargetKind::File {
        base.push("__lib__");
    } else if project.manifest_path().is_some() {
        base.push(canonical_key(path).file_name().unwrap_or_default());
    }
    base
}

fn locate_compile_error(error: CompileError, sources: &ProjectSources) -> CompileError {
    if error.source_name().is_some() {
        return error;
    }
    let Some((source_name, source)) = sources.location(error.span.source) else {
        return error;
    };
    error.with_source(source_name, source)
}
