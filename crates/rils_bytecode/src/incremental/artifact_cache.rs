//! Persistent content-addressed Tier 1 artifact cache (`--cache-dir`).

use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use rils_compiler::FunctionUnitCache;

use crate::{BytecodeModule, RilsLibrary};

use super::fingerprint::format_digest_hex;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug)]
pub(crate) struct ArtifactDiskCache {
    artifacts_dir: PathBuf,
    mir_units_dir: PathBuf,
}

impl ArtifactDiskCache {
    pub(crate) fn new(cache_dir: &Path) -> Self {
        Self {
            artifacts_dir: cache_dir.join("artifacts"),
            mir_units_dir: cache_dir.join("mir_units"),
        }
    }

    pub(crate) fn load_module(&self, digest: u128) -> Option<BytecodeModule> {
        let path = self.module_path(digest);
        let bytes = fs::read(&path).ok()?;
        // Always run full format + verifier checks on cached artifacts; silently fall back
        // to recompilation if the cache entry is corrupt or from another format version.
        BytecodeModule::from_bytes(&bytes).ok()
    }

    pub(crate) fn store_module(&self, digest: u128, module: &BytecodeModule) {
        let Ok(bytes) = module.to_bytes() else {
            return;
        };
        let _ = write_atomic(&self.module_path(digest), &bytes);
    }

    pub(crate) fn load_library(&self, digest: u128) -> Option<RilsLibrary> {
        let path = self.library_path(digest);
        let bytes = fs::read(&path).ok()?;
        RilsLibrary::from_bytes(&bytes).ok()
    }

    pub(crate) fn store_library(&self, digest: u128, library: &RilsLibrary) {
        let Ok(bytes) = library.to_bytes() else {
            return;
        };
        let _ = write_atomic(&self.library_path(digest), &bytes);
    }

    pub(crate) fn load_mir_cache(&self, project_digest: u128) -> Option<FunctionUnitCache> {
        let path = self.mir_cache_path(project_digest);
        let bytes = fs::read(&path).ok()?;
        FunctionUnitCache::from_bytes(&bytes).ok()
    }

    pub(crate) fn store_mir_cache(&self, project_digest: u128, cache: &FunctionUnitCache) {
        let Ok(bytes) = cache.to_bytes() else {
            return;
        };
        let _ = write_atomic(&self.mir_cache_path(project_digest), &bytes);
    }

    fn module_path(&self, digest: u128) -> PathBuf {
        self.artifacts_dir
            .join(format!("{}.rilsbc", format_digest_hex(digest)))
    }

    fn library_path(&self, digest: u128) -> PathBuf {
        self.artifacts_dir
            .join(format!("{}.rilslib", format_digest_hex(digest)))
    }

    fn mir_cache_path(&self, project_digest: u128) -> PathBuf {
        self.mir_units_dir
            .join(format!("{}.rilsmir", format_digest_hex(project_digest)))
    }
}

fn write_atomic(target: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    let serial = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let temp = target.with_extension(format!("tmp.{pid}.{serial}"));
    fs::write(&temp, bytes)?;
    if let Err(err) = fs::rename(&temp, target) {
        // On Windows, `rename` fails if destination already exists from a concurrent build.
        if target.exists() {
            let _ = fs::remove_file(target);
            if fs::rename(&temp, target).is_ok() {
                return Ok(());
            }
        }
        let _ = fs::remove_file(&temp);
        return Err(err);
    }
    Ok(())
}
