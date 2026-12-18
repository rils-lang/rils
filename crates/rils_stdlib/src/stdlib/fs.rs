//! Filesystem functions implemented by the host Rust standard library.

use rils_stdlib_macros::decl_rils;

#[decl_rils(std::fs)]
mod native {
    use super::super::{prelude::Result, string::String};
    use crate::stdlib::io::Error;

    fn error(path: &str, cause: std::io::Error) -> Error {
        Error {
            kind: cause.kind(),
            message: cause.to_string(),
            path: Some(path.to_owned()),
        }
    }

    fn convert<T>(path: &str, result: std::io::Result<T>) -> Result<T, Error> {
        match result {
            Ok(value) => Result::Ok(value),
            Err(cause) => Result::Err(error(path, cause)),
        }
    }

    /// Reads a UTF-8 file.
    #[rils_fn]
    pub fn read_to_string(path: &str) -> Result<String, rils_stdlib::stdlib::io::Error> {
        match convert(path, std::fs::read_to_string(path)) {
            Result::Ok(value) => Result::Ok(value.into()),
            Result::Err(error) => Result::Err(error),
        }
    }

    /// Reads the entire contents of a file into a raw byte vector.
    #[rils_fn]
    pub fn read(path: &str) -> Result<Vec<u8>, rils_stdlib::stdlib::io::Error> {
        convert(path, std::fs::read(path))
    }

    /// Copies the contents and permissions of `from` to `to`, returning the number of bytes copied.
    #[rils_fn]
    pub fn copy(from: &str, to: &str) -> Result<u64, rils_stdlib::stdlib::io::Error> {
        convert(from, std::fs::copy(from, to))
    }

    /// Writes a UTF-8 file.
    #[rils_fn]
    pub fn write(path: &str, contents: &str) -> Result<(), rils_stdlib::stdlib::io::Error> {
        convert(path, std::fs::write(path, contents))
    }

    /// Appends to a UTF-8 file.
    #[rils_fn]
    pub fn append(path: &str, contents: &str) -> Result<(), rils_stdlib::stdlib::io::Error> {
        use std::io::Write;
        let result = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .and_then(|mut file| file.write_all(contents.as_bytes()));
        convert(path, result)
    }

    /// Checks whether a path exists.
    #[rils_fn]
    pub fn try_exists(path: &str) -> Result<bool, rils_stdlib::stdlib::io::Error> {
        convert(path, std::path::Path::new(path).try_exists())
    }

    /// Returns `true` if `path` exists on disk and points at a regular file (following symlinks).
    #[rils_fn]
    pub fn is_file(path: &str) -> bool {
        std::path::Path::new(path).is_file()
    }

    /// Returns `true` if `path` exists on disk and points at a directory (following symlinks).
    #[rils_fn]
    pub fn is_dir(path: &str) -> bool {
        std::path::Path::new(path).is_dir()
    }

    /// Returns the canonical, absolute form of `path` with all intermediate components normalized
    /// and symbolic links resolved.
    #[rils_fn]
    pub fn canonicalize(path: &str) -> Result<String, rils_stdlib::stdlib::io::Error> {
        let result = std::fs::canonicalize(path).and_then(|resolved| {
            resolved
                .into_os_string()
                .into_string()
                .map(Into::into)
                .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, "non-UTF-8 path"))
        });
        convert(path, result)
    }

    /// Creates a directory tree.
    #[rils_fn]
    pub fn create_dir_all(path: &str) -> Result<(), rils_stdlib::stdlib::io::Error> {
        convert(path, std::fs::create_dir_all(path))
    }

    /// Removes a file.
    #[rils_fn]
    pub fn remove_file(path: &str) -> Result<(), rils_stdlib::stdlib::io::Error> {
        convert(path, std::fs::remove_file(path))
    }

    /// Removes an empty directory.
    #[rils_fn]
    pub fn remove_dir(path: &str) -> Result<(), rils_stdlib::stdlib::io::Error> {
        convert(path, std::fs::remove_dir(path))
    }

    /// Removes a directory and all of its contents recursively.
    #[rils_fn]
    pub fn remove_dir_all(path: &str) -> Result<(), rils_stdlib::stdlib::io::Error> {
        convert(path, std::fs::remove_dir_all(path))
    }

    /// Lists directory entries.
    #[rils_fn]
    pub fn read_dir(path: &str) -> Result<Vec<String>, rils_stdlib::stdlib::io::Error> {
        let result = std::fs::read_dir(path).and_then(|entries| {
            let mut paths = entries
                .map(|entry| {
                    entry.and_then(|entry| {
                        entry.path().to_str().map(String::from).ok_or_else(|| {
                            std::io::Error::new(std::io::ErrorKind::InvalidData, "non-UTF-8 path")
                        })
                    })
                })
                .collect::<std::io::Result<Vec<_>>>()?;
            paths.sort();
            Ok(paths)
        });
        convert(path, result)
    }
}

pub use native::{
    append, canonicalize, copy, create_dir_all, is_dir, is_file, read, read_dir, read_to_string,
    remove_dir, remove_dir_all, remove_file, try_exists, write,
};
