//! Shared discovery and dependency tracking for declaration-owned native registries.

use std::{
    fs,
    path::{Path, PathBuf},
};

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{Error, LitStr};

pub(crate) struct Source {
    pub(crate) syntax: syn::File,
    pub(crate) module: TokenStream,
    pub(crate) dependency: TokenStream,
}

/// Keep all annotated modules in the aggregate callback. Each consumer chooses
/// its declarations without reading another Cargo package's source directory.
pub(crate) fn definition_tokens(source: &syn::File) -> syn::Result<TokenStream> {
    let mut definitions = Vec::new();
    for item in &source.items {
        let syn::Item::Mod(module) = item else {
            continue;
        };
        let Some(attribute) = module
            .attrs
            .iter()
            .find(|attribute| attribute.path().is_ident("decl_rils"))
        else {
            continue;
        };
        let path: syn::Path = attribute.parse_args()?;
        definitions.push(quote!(#path; #module));
    }
    Ok(quote!(#(#definitions)*))
}

pub(crate) fn collect(folder: &LitStr) -> syn::Result<Vec<Source>> {
    let manifest = std::env::var("CARGO_MANIFEST_DIR")
        .map_err(|_| Error::new_spanned(folder, "CARGO_MANIFEST_DIR is unavailable"))?;
    let root = PathBuf::from(manifest).join(folder.value());
    if !root.is_dir() {
        return Err(Error::new_spanned(
            folder,
            "native registry source folder does not exist",
        ));
    }
    let mut files = Vec::new();
    visit(&root, &root, &mut files).map_err(|error| Error::new_spanned(folder, error))?;
    files.sort();
    files
        .into_iter()
        .map(|relative| {
            let source = fs::read_to_string(root.join(&relative))
                .map_err(|error| Error::new_spanned(folder, error))?;
            let syntax = syn::parse_file(&source)?;
            let mut segments = relative
                .components()
                .map(|segment| segment.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>();
            let file = segments.pop().expect("visited source has a filename");
            let stem = file.strip_suffix(".rs").expect("visited Rust source");
            if stem != "mod" {
                segments.push(stem.to_owned());
            }
            let path = segments.iter().map(|segment| format_ident!("{segment}"));
            let module = if segments.is_empty() {
                quote!(crate::stdlib)
            } else {
                quote!(crate::stdlib::#(#path)::*)
            };
            let tracked = format!(
                "{}/{}",
                folder.value().replace('\\', "/"),
                relative.to_string_lossy().replace('\\', "/")
            );
            let dependency = quote!(
                const _: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/", #tracked));
            );
            Ok(Source {
                syntax,
                module,
                dependency,
            })
        })
        .collect()
}

fn visit(root: &Path, folder: &Path, files: &mut Vec<PathBuf>) -> Result<(), String> {
    for entry in fs::read_dir(folder).map_err(|error| error.to_string())? {
        let path = entry.map_err(|error| error.to_string())?.path();
        if path.is_dir() {
            visit(root, &path, files)?;
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(
                path.strip_prefix(root)
                    .map_err(|error| error.to_string())?
                    .to_owned(),
            );
        }
    }
    Ok(())
}
