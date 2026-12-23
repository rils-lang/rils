//! Deterministic content fingerprinting for incremental bytecode builds.

use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

use rils_compiler::{Fingerprint128, incremental::INCREMENTAL_COMPILER_SCHEMA_VERSION};
use rils_frontend::{lexer, token::TokenKind};
use rils_project::Project;

use crate::{
    BYTECODE_FORMAT_VERSION, BYTECODE_HOST_ABI_VERSION, BYTECODE_LANGUAGE_VERSION, CompileError,
    HostContract, source::Span,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BuildTargetKind {
    File,
    LibraryFile,
    LibraryProject,
}

impl BuildTargetKind {
    const fn tag(self) -> u8 {
        match self {
            Self::File => 1,
            Self::LibraryFile => 2,
            Self::LibraryProject => 3,
        }
    }
}

pub(crate) struct ProjectFingerprint {
    pub(crate) digest: u128,
    pub(crate) input_files: Vec<PathBuf>,
}

/// Computes a deterministic 128-bit fingerprint covering every source, manifest, and host
/// contract input of `entry_path` / `project` without running parsing or semantic analysis.
pub(crate) fn compute_project_fingerprint(
    entry_path: &Path,
    project: &Project,
    host: &HostContract,
    target: BuildTargetKind,
) -> Result<ProjectFingerprint, CompileError> {
    let mut files: Vec<PathBuf> = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut push_file = |path: &Path| {
        let key = canonical_key(path);
        if seen.insert(key.clone()) {
            files.push(key);
        }
    };

    if let Some(manifest) = project.manifest_path() {
        push_file(manifest);
    }
    for manifest in project.host_manifests() {
        push_file(manifest);
    }

    if project.manifest_path().is_some() {
        push_file(entry_path);
        let skip_bin = (target == BuildTargetKind::LibraryProject)
            .then(|| project.bin_root().map(canonical_key))
            .flatten();
        if let Some(prelude) = project.prelude() {
            push_file(prelude);
        }
        for dependency in project.dependencies() {
            let dependency_manifest = dependency.root.join(rils_project::PROJECT_FILE_NAME);
            if dependency_manifest.is_file() {
                push_file(&dependency_manifest);
            }
            push_file(&dependency.lib_root);
            if let Some(prelude) = dependency.prelude.as_deref() {
                push_file(prelude);
            }
            for file in &dependency.source_files {
                push_file(file);
            }
        }
        for file in project.source_files() {
            if skip_bin
                .as_ref()
                .is_some_and(|bin| canonical_key(file) == *bin)
            {
                continue;
            }
            push_file(file);
        }
    } else {
        collect_legacy_files(entry_path, &mut seen, &mut files)?;
    }

    files.sort();

    let mut h = Fingerprint128::new();
    h.write_u32(INCREMENTAL_COMPILER_SCHEMA_VERSION);
    h.write_u32(u32::from(BYTECODE_FORMAT_VERSION));
    h.write_u32(u32::from(BYTECODE_LANGUAGE_VERSION.0));
    h.write_u32(u32::from(BYTECODE_LANGUAGE_VERSION.1));
    h.write_u32(u32::from(BYTECODE_LANGUAGE_VERSION.2));
    h.write_u32(BYTECODE_HOST_ABI_VERSION);
    h.write_u8(target.tag());
    h.write_str(project.name());
    h.write_str(&canonical_key(entry_path).to_string_lossy());
    h.write_str(&host.contract_hash());

    h.write_usize(files.len());
    for file in &files {
        let bytes = fs::read(file).map_err(|error| {
            CompileError::new(
                format!("failed to read `{}`: {error}", file.display()),
                Span::default(),
            )
        })?;
        h.write_str(&file.to_string_lossy());
        h.write_usize(bytes.len());
        h.write_bytes(&bytes);
    }

    Ok(ProjectFingerprint {
        digest: h.finish(),
        input_files: files,
    })
}

fn collect_legacy_files(
    entry_path: &Path,
    seen: &mut HashSet<PathBuf>,
    files: &mut Vec<PathBuf>,
) -> Result<(), CompileError> {
    let key = canonical_key(entry_path);
    if !seen.insert(key.clone()) {
        return Ok(());
    }
    files.push(key);

    let source = fs::read_to_string(entry_path).map_err(|error| {
        CompileError::new(
            format!("failed to load `{}`: {error}", entry_path.display()),
            Span::default(),
        )
    })?;
    let Ok(tokens) = lexer::lex(&source) else {
        // Defer lex errors to the regular compilation path with accurate diagnostics.
        return Ok(());
    };
    let base = entry_path.parent().unwrap_or_else(|| Path::new("."));
    let mut i = 0;
    while i + 2 < tokens.len() {
        if tokens[i].kind == TokenKind::Mod
            && let TokenKind::Identifier(name) = &tokens[i + 1].kind
            && tokens[i + 2].kind == TokenKind::Semicolon
        {
            let flat = base.join(format!("{name}.rils"));
            let nested = base.join(name.as_str()).join("mod.rils");
            if flat.is_file() {
                collect_legacy_files(&flat, seen, files)?;
            } else if nested.is_file() {
                collect_legacy_files(&nested, seen, files)?;
            }
            i += 3;
            continue;
        }
        i += 1;
    }
    Ok(())
}

pub(crate) fn canonical_key(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

pub(crate) fn format_digest_hex(digest: u128) -> String {
    format!("{digest:032x}")
}
