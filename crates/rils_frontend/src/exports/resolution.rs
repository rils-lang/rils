//! Monotone re-export resolution. Aliases retain their declaration identity.
use super::{ExportTable, ExportVisibility, PackageScopes, join_path};
use crate::{
    SourceId,
    analysis::{AnalysisDiagnostic, ExternalModuleExport},
    ast::{Program, Stmt, UseImport, UseImportKind},
};

pub fn module_candidates(prefix: &[String], path: &[String]) -> Vec<String> {
    module_candidates_in_package(&PackageScopes::default(), prefix, path)
}

pub(crate) fn module_candidates_in_package(
    packages: &PackageScopes,
    prefix: &[String],
    path: &[String],
) -> Vec<String> {
    module_candidates_in_package_for_source(packages, prefix, SourceId::UNKNOWN, path)
}

pub(crate) fn module_candidates_in_package_for_source(
    packages: &PackageScopes,
    prefix: &[String],
    source: SourceId,
    path: &[String],
) -> Vec<String> {
    let pkg_root = packages.package_root_for(prefix, source);
    let effective_prefix: &[String] = if prefix.is_empty() && !pkg_root.is_empty() {
        &pkg_root
    } else {
        prefix
    };
    let Some(first) = path.first().map(String::as_str) else {
        let pkg_str = pkg_root.join("::");
        let prefix_str = effective_prefix.join("::");
        return if prefix_str == pkg_str {
            vec![pkg_str]
        } else {
            vec![prefix_str, pkg_str]
        };
    };
    if matches!(first, "crate" | "self" | "super") {
        let mut result = if first == "crate" {
            pkg_root.clone()
        } else {
            effective_prefix.to_vec()
        };
        for segment in path {
            match segment.as_str() {
                "crate" => {
                    result.clear();
                    result.extend(pkg_root.iter().cloned());
                }
                "self" => {}
                "super" => {
                    if result.len() <= pkg_root.len() {
                        return Vec::new();
                    }
                    result.pop();
                }
                other => {
                    if pkg_root.is_empty() && result.is_empty() && packages.is_dependency(other) {
                        return Vec::new();
                    }
                    result.push(other.to_owned());
                }
            }
        }
        return vec![result.join("::")];
    }
    let joined = path.join("::");
    let mut candidates = Vec::new();
    let prefix_str = effective_prefix.join("::");
    if !prefix_str.is_empty() {
        candidates.push(join_path(&prefix_str, &joined));
    }
    if !pkg_root.is_empty() {
        let pkg_str = pkg_root.join("::");
        let pkg_candidate = join_path(&pkg_str, &joined);
        if !candidates.contains(&pkg_candidate) {
            candidates.push(pkg_candidate);
        }
        // Inside a dependency package, bare `<own_pkg>::...`, `core::...`, `std::...`,
        // or host roots may resolve directly at `""`, but sibling dependencies do not
        // (except from the root project's own dual-target `lib.rils`).
        if (!packages.is_dependency(first) || packages.can_access_root_package(&pkg_root, first))
            && !candidates.contains(&joined)
        {
            candidates.push(joined);
        }
    } else if !candidates.contains(&joined) {
        candidates.push(joined);
    }
    candidates
}

pub fn resolve_module_path(
    exports: &ExportTable,
    prefix: &[String],
    path: &[String],
) -> Option<String> {
    resolve_module_path_in_package(
        exports,
        &PackageScopes::default(),
        prefix,
        SourceId::UNKNOWN,
        path,
    )
}

pub(crate) fn resolve_module_path_in_package(
    exports: &ExportTable,
    packages: &PackageScopes,
    prefix: &[String],
    source: SourceId,
    path: &[String],
) -> Option<String> {
    let pkg_root = packages.package_root_for(prefix, source);
    let visibility_caller: &[String] = if prefix.is_empty() && !pkg_root.is_empty() {
        &pkg_root
    } else {
        prefix
    };
    for candidate in module_candidates_in_package_for_source(packages, prefix, source, path) {
        if candidate.is_empty() && exports.contains_key("") {
            return Some(candidate);
        }
        let mut current = String::new();
        let mut valid = true;
        for (index, segment) in candidate
            .split("::")
            .filter(|part| !part.is_empty())
            .enumerate()
        {
            let direct = join_path(&current, segment);
            let bindings = exports
                .get(&current)
                .into_iter()
                .flatten()
                .filter(|export| export.name == segment)
                .collect::<Vec<_>>();
            // Inside a dependency package, never resolve consumer source modules mounted at `""`.
            if index == 0
                && !pkg_root.is_empty()
                && !packages.can_access_root_package(&pkg_root, segment)
                && bindings.iter().any(|export| export.span.is_some())
            {
                valid = false;
                break;
            }
            // External tables may supply a module's members without a module binding.
            if bindings.is_empty() && exports.contains_key(&direct) {
                if index == 0
                    && !pkg_root.is_empty()
                    && !packages.can_access_root_package(&pkg_root, segment)
                {
                    valid = false;
                    break;
                }
                current = direct;
                continue;
            }
            let Some(module) = unique(bindings.into_iter().filter(|export| {
                export.visibility.visible_from(visibility_caller)
                    && export.target_module.is_some()
                    && !(index == 0
                        && !pkg_root.is_empty()
                        && !packages.can_access_root_package(&pkg_root, segment)
                        && export.span.is_some())
            })) else {
                valid = false;
                break;
            };
            current = module.target_module.clone().expect("module export");
        }
        if valid && exports.contains_key(&current) {
            return Some(current);
        }
    }
    None
}

fn candidates_in_package<'a>(
    exports: &'a ExportTable,
    packages: &PackageScopes,
    prefix: &[String],
    source: SourceId,
    path: &[String],
) -> Vec<&'a ExternalModuleExport> {
    let Some(name) = path.last() else {
        return Vec::new();
    };
    let pkg_root = packages.package_root_for(prefix, source);
    let visibility_caller: &[String] = if prefix.is_empty() && !pkg_root.is_empty() {
        &pkg_root
    } else {
        prefix
    };
    if path.len() == 2
        && packages
            .external_package_via_crate_for_source(prefix, source, path)
            .is_some()
    {
        return Vec::new();
    }
    let Some(module) =
        resolve_module_path_in_package(exports, packages, prefix, source, &path[..path.len() - 1])
    else {
        return Vec::new();
    };
    exports
        .get(&module)
        .into_iter()
        .flatten()
        .filter(|export| {
            export.name == *name
                && export.visibility.visible_from(visibility_caller)
                && !(module.is_empty()
                    && !pkg_root.is_empty()
                    && !packages.can_access_root_package(&pkg_root, name.as_str())
                    && export.span.is_some())
        })
        .collect()
}

fn unique<'a>(
    mut values: impl Iterator<Item = &'a ExternalModuleExport>,
) -> Option<&'a ExternalModuleExport> {
    let first = values.next()?;
    values
        .all(|value| same_declaration(first, value))
        .then_some(first)
}

fn same_declaration(left: &ExternalModuleExport, right: &ExternalModuleExport) -> bool {
    left.kind == right.kind
        && if left.external_function.is_some() || right.external_function.is_some() {
            left.external_function == right.external_function
        } else if left.span.is_none() && right.span.is_none() {
            left.canonical_path == right.canonical_path
        } else {
            left.span == right.span && left.target_module == right.target_module
        }
}

pub fn resolve_export<'a>(
    exports: &'a ExportTable,
    prefix: &[String],
    path: &[String],
) -> Option<&'a ExternalModuleExport> {
    resolve_export_in_package(
        exports,
        &PackageScopes::default(),
        prefix,
        SourceId::UNKNOWN,
        path,
    )
}

pub(crate) fn resolve_export_in_package<'a>(
    exports: &'a ExportTable,
    packages: &PackageScopes,
    prefix: &[String],
    source: SourceId,
    path: &[String],
) -> Option<&'a ExternalModuleExport> {
    unique(candidates_in_package(exports, packages, prefix, source, path).into_iter())
}

/// Visible declarations introduced by an ordinary or wildcard import.
pub fn import_declarations<'a>(
    table: &'a ExportTable,
    module: &[String],
    import: &UseImport,
) -> Vec<&'a ExternalModuleExport> {
    import_declarations_in_package(
        table,
        &PackageScopes::default(),
        module,
        SourceId::UNKNOWN,
        import,
    )
}

pub(crate) fn import_declarations_in_package<'a>(
    table: &'a ExportTable,
    packages: &PackageScopes,
    module: &[String],
    source: SourceId,
    import: &UseImport,
) -> Vec<&'a ExternalModuleExport> {
    if import.kind == UseImportKind::Single {
        return resolve_export_in_package(table, packages, module, source, &import.path)
            .into_iter()
            .collect();
    }
    let pkg_root = packages.package_root_for(module, source);
    let visibility_caller: &[String] = if module.is_empty() && !pkg_root.is_empty() {
        &pkg_root
    } else {
        module
    };
    resolve_module_path_in_package(table, packages, module, source, &import.path)
        .and_then(|owner| table.get(&owner))
        .into_iter()
        .flatten()
        .filter(|entry| {
            entry.visibility.glob_visible_from(visibility_caller)
                || entry.kind == crate::analysis::SymbolKind::Variant
                    && entry.visibility.visible_from(visibility_caller)
        })
        .collect()
}

struct Reexport<'a> {
    module: Vec<String>,
    import: &'a UseImport,
    source: SourceId,
    is_prelude: bool,
    trusted: bool,
    visibility: ExportVisibility,
    public: bool,
}

fn collect<'a>(
    statements: &'a [Stmt],
    prefix: &[String],
    program: &Program,
    edges: &mut Vec<Reexport<'a>>,
    packages: &super::PackageScopes,
) {
    for statement in statements {
        match statement {
            Stmt::Use {
                visibility,
                imports,
                ..
            } => {
                for import in imports {
                    edges.push(Reexport {
                        module: prefix.to_vec(),
                        import,
                        source: import.span.source,
                        is_prelude: prefix.is_empty()
                            && packages.is_prelude_source(import.span.source),
                        visibility: packages.binding(visibility, prefix, import.span.source),
                        public: visibility.is_explicit(),
                        trusted: program.language_declaration_spans.iter().any(|span| {
                            span.source == import.span.source
                                && span.start <= import.span.start
                                && import.span.end <= span.end
                        }),
                    });
                }
            }
            Stmt::Module {
                name,
                statements: Some(children),
                ..
            } => {
                let mut child = prefix.to_vec();
                child.push(name.clone());
                collect(children, &child, program, edges, packages);
            }
            _ => {}
        }
    }
}

fn imported<'a>(
    exports: &'a ExportTable,
    packages: &PackageScopes,
    edge: &Reexport<'_>,
) -> Vec<&'a ExternalModuleExport> {
    if edge.import.kind == UseImportKind::Glob {
        return import_declarations_in_package(
            exports,
            packages,
            &edge.module,
            edge.source,
            edge.import,
        )
        .into_iter()
        .filter(|entry| {
            entry.kind == crate::analysis::SymbolKind::Variant
                || entry.declaration_visibility.permits(&edge.visibility)
        })
        .collect();
    }
    if edge.trusted
        && let Some((owner, variant)) = rils_builtins::builtin_variant(&edge.import.path.join("::"))
    {
        return exports
            .values()
            .flatten()
            .filter(|export| {
                export.kind == crate::analysis::SymbolKind::Variant
                    && export.name == variant.name
                    && export.module_path.rsplit("::").next()
                        == Some(owner.path.rsplit("::").next().unwrap_or(owner.path))
            })
            .collect();
    }
    // Builtin source files use catalog names independently of their physical
    // package layout. Only a trusted declaration may use this lookup.
    if edge.trusted && edge.import.path.len() == 1 {
        let name = &edge.import.path[0];
        if let Some(builtin) = rils_builtins::BUILTINS
            .iter()
            .find(|builtin| builtin.path.rsplit("::").next() == Some(name))
        {
            use crate::analysis::SymbolKind;
            use rils_builtins::BuiltinKind;
            let kind = match builtin.kind {
                BuiltinKind::Function => SymbolKind::Function,
                BuiltinKind::Module => SymbolKind::Module,
                BuiltinKind::Trait => SymbolKind::Trait,
                _ => SymbolKind::Type,
            };
            return exports
                .values()
                .flatten()
                .filter(|export| export.name == *name && export.kind == kind)
                .collect();
        }
    }
    candidates_in_package(
        exports,
        packages,
        &edge.module,
        edge.source,
        &edge.import.path,
    )
}

pub fn resolve_reexports<'a>(
    exports: &mut ExportTable,
    units: impl IntoIterator<Item = (&'a [String], &'a Program)>,
) -> Vec<AnalysisDiagnostic> {
    resolve_package_reexports(exports, units, &Default::default())
}

pub(crate) fn resolve_package_reexports<'a>(
    exports: &mut ExportTable,
    units: impl IntoIterator<Item = (&'a [String], &'a Program)>,
    packages: &super::PackageScopes,
) -> Vec<AnalysisDiagnostic> {
    let mut edges = Vec::new();
    for (path, program) in units {
        collect(&program.statements, path, program, &mut edges, packages);
    }
    loop {
        let mut additions = Vec::new();
        for edge in &edges {
            for original in imported(exports, packages, edge) {
                if !original.declaration_visibility.permits(&edge.visibility) {
                    continue;
                }
                let mut export = original.clone();
                export.visibility = edge.visibility.clone();
                export.is_prelude = edge.is_prelude;
                if let Some(name) = edge.import.binding_name() {
                    export.name = name.into();
                }
                additions.push((edge.module.join("::"), export));
            }
        }
        let mut changed = false;
        for (module, export) in additions {
            let values = exports.entry(module).or_default();
            if !values.iter().any(|value| {
                value.name == export.name
                    && same_declaration(value, &export)
                    && value.visibility == export.visibility
                    && value.is_prelude == export.is_prelude
            }) {
                values.push(export);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let mut diagnostics = Vec::new();
    for edge in edges {
        // Ordinary imports already receive source access diagnostics. Here they
        // only provide lexical bindings for the public export graph.
        if !edge.public {
            continue;
        }
        if let Some(dep) = packages.external_package_via_crate_for_source(
            &edge.module,
            edge.source,
            &edge.import.path,
        ) {
            diagnostics.push(AnalysisDiagnostic::error(
                format!(
                    "external package `{dep}` cannot be referenced via `crate::{dep}`; use `{dep}::...` directly"
                ),
                edge.import.span,
            ));
            continue;
        }
        let imports = imported(exports, packages, &edge);
        if imports
            .iter()
            .any(|export| !export.declaration_visibility.permits(&edge.visibility))
        {
            diagnostics.push(AnalysisDiagnostic::error(
                format!(
                    "cannot publicly re-export private declaration `{}`",
                    edge.import.path.join("::")
                ),
                edge.import.span,
            ));
            continue;
        }
        if imports.is_empty() {
            let known_empty_module = edge.import.kind == UseImportKind::Glob
                && resolve_module_path_in_package(
                    exports,
                    packages,
                    &edge.module,
                    edge.source,
                    &edge.import.path,
                )
                .is_some();
            let builtin = edge.trusted
                && (rils_builtins::builtin_variant(&edge.import.path.join("::")).is_some()
                    || (edge.import.path.len() == 1
                        && (rils_builtins::builtin(&edge.import.path[0]).is_some()
                            || rils_builtins::BUILTIN_MODULES.iter().any(|module| {
                                module.members.contains(&edge.import.path[0].as_str())
                            }))));
            if !known_empty_module && !builtin {
                diagnostics.push(AnalysisDiagnostic::error(
                    format!(
                        "cannot resolve public re-export `{}` (missing, private, or cyclic import)",
                        edge.import.path.join("::")
                    ),
                    edge.import.span,
                ));
            }
        } else {
            let destination = exports
                .get(&edge.module.join("::"))
                .expect("resolved destination");
            for original in imports {
                let name = edge.import.binding_name().unwrap_or(&original.name);
                if unique(destination.iter().filter(|export| export.name == name)).is_none() {
                    diagnostics.push(AnalysisDiagnostic::error(
                        format!("ambiguous public re-export `{name}`"),
                        edge.import.span,
                    ));
                }
            }
        }
    }
    diagnostics.sort_by_key(|error| (error.span.source, error.span.start, error.span.end));
    diagnostics.dedup_by(|left, right| left.span == right.span && left.message == right.message);
    diagnostics
}
