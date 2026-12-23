//! The two module passes have different export inputs. Keep at most one result
//! per module per pass; project-wide linking always sees the current bodies.
use super::module_deps::{UnitDependencies, compute_affected_units};
use super::*;
use crate::{
    ast::{Program, Stmt},
    database::DeclarationIdentities,
    exports::ExportTable,
};
use std::{
    borrow::Cow,
    collections::{BTreeMap, HashSet},
    sync::Arc,
};

pub(super) type Unit = (SourceId, Vec<String>, Program);

#[derive(Clone, Debug, Default)]
pub(crate) struct ModuleCache {
    graph: ModuleGraph,
    host: String,
    scripts: BTreeMap<String, String>,
    identities: DeclarationIdentities,
    pub(super) units: Arc<[Unit]>,
    pub(super) unit_deps: Vec<UnitDependencies>,
    pub(super) first: Pass,
    pub(super) second: Pass,
}

impl ModuleCache {
    pub(super) fn prepare(
        &mut self,
        units: &[Unit],
        syntax: &ProjectSyntax,
        graph: &ModuleGraph,
        host: String,
    ) {
        let has_prelude = syntax.roots().len() != 0;
        let unit_is_prelude: Vec<bool> = (0..units.len()).map(|i| has_prelude && i == 0).collect();
        let unit_packages: Vec<Option<&str>> = units
            .iter()
            .enumerate()
            .map(|(i, (source, _, _))| {
                if unit_is_prelude[i] {
                    None
                } else {
                    graph
                        .module_for_source(*source)
                        .and_then(|module| graph.package_name(module.id))
                }
            })
            .collect();
        let new_deps: Vec<UnitDependencies> = units
            .iter()
            .enumerate()
            .map(|(i, (_, path, program))| {
                UnitDependencies::extract(path, unit_is_prelude[i], program)
            })
            .collect();

        let structurally_same = self.graph == *graph
            && self.host == host
            && self.scripts == syntax.scripts
            && self.units.len() == units.len()
            && self
                .units
                .iter()
                .zip(units)
                .all(|((s1, p1, _), (s2, p2, _))| s1 == s2 && p1 == p2);

        self.first.units.resize(units.len(), None);
        self.second.units.resize(units.len(), None);

        if !structurally_same {
            self.first.units.fill(None);
            self.second.units.fill(None);
        } else {
            let changed_id_sources = self.identities.changed_id_sets(&syntax.identities);
            let mut changed_decl_indices = Vec::new();
            for (i, (source, _, new_program)) in units.iter().enumerate() {
                if !same_declarations(&self.units[i].2, new_program)
                    || changed_id_sources.contains(source)
                {
                    changed_decl_indices.push(i);
                }
            }
            let affected = if changed_decl_indices.is_empty() {
                HashSet::new()
            } else {
                compute_affected_units(
                    units,
                    &self.units,
                    &new_deps,
                    &unit_packages,
                    &unit_is_prelude,
                    &changed_decl_indices,
                )
            };
            for (i, (_, _, program)) in units.iter().enumerate() {
                if affected.contains(&i) || self.units[i].2 != *program {
                    self.first.units[i] = None;
                    self.second.units[i] = None;
                }
            }
        }
        self.graph.clone_from(graph);
        self.host = host;
        self.scripts.clone_from(&syntax.scripts);
        self.identities = syntax.identities.clone();
        self.unit_deps = new_deps;
    }
}

fn same_declarations(old: &Program, new: &Program) -> bool {
    old.language_declaration_spans == new.language_declaration_spans
        && same_statements(&old.statements, &new.statements)
}

fn same_statements(old: &[Stmt], new: &[Stmt]) -> bool {
    old.len() == new.len()
        && old.iter().zip(new).all(|(a, b)| {
            a == b
                || function_header(a).is_some_and(|header| Some(header) == function_header(b))
                || same_impl_declarations(a, b)
                || same_inline_module_declarations(a, b)
        })
}

fn same_inline_module_declarations(a: &Stmt, b: &Stmt) -> bool {
    let (
        Stmt::Module {
            visibility: vis_a,
            name: name_a,
            name_span: nspan_a,
            statements: Some(stmts_a),
            span: span_a,
        },
        Stmt::Module {
            visibility: vis_b,
            name: name_b,
            name_span: nspan_b,
            statements: Some(stmts_b),
            span: span_b,
        },
    ) = (a, b)
    else {
        return false;
    };
    vis_a == vis_b
        && name_a == name_b
        && nspan_a == nspan_b
        && span_a.source == span_b.source
        && span_a.start == span_b.start
        && same_statements(stmts_a, stmts_b)
}

fn same_impl_declarations(a: &Stmt, b: &Stmt) -> bool {
    let (
        Stmt::Impl {
            generic_parameters: gp_a,
            trait_name: tn_a,
            trait_arguments: ta_a,
            target: target_a,
            associated_types: assoc_a,
            methods: methods_a,
            span: span_a,
        },
        Stmt::Impl {
            generic_parameters: gp_b,
            trait_name: tn_b,
            trait_arguments: ta_b,
            target: target_b,
            associated_types: assoc_b,
            methods: methods_b,
            span: span_b,
        },
    ) = (a, b)
    else {
        return false;
    };
    gp_a == gp_b
        && tn_a == tn_b
        && ta_a == ta_b
        && target_a == target_b
        && assoc_a == assoc_b
        && span_a.source == span_b.source
        && span_a.start == span_b.start
        && methods_a.len() == methods_b.len()
        && methods_a.iter().zip(methods_b).all(|(ma, mb)| {
            ma.visibility == mb.visibility
                && ma.definition_module == mb.definition_module
                && ma.attributes == mb.attributes
                && ma.name == mb.name
                && ma.name_span == mb.name_span
                && ma.generic_parameters == mb.generic_parameters
                && ma.parameters == mb.parameters
                && ma.return_type == mb.return_type
                && ma.span.source == mb.span.source
                && ma.span.start == mb.span.start
                && ma.body.span.start == mb.body.span.start
                && ((ma.return_type.is_some()
                    && ma
                        .parameters
                        .iter()
                        .all(|p| p.name == "self" || p.type_annotation.is_some()))
                    || ma.body == mb.body)
        })
}

// The project declaration resolver reads the header of a free function. A
// different body end is harmless; a later declaration moving is checked at
// that declaration. Keep trait defaults, impl bodies and other items exact.
fn function_header(stmt: &Stmt) -> Option<impl PartialEq + '_> {
    let Stmt::Function {
        visibility,
        attributes,
        name,
        name_span,
        generic_parameters,
        parameters,
        return_type,
        body,
        span,
    } = stmt
    else {
        return None;
    };
    if return_type.is_none() || parameters.iter().any(|p| p.type_annotation.is_none()) {
        return None;
    }
    Some((
        visibility,
        attributes,
        name,
        name_span,
        generic_parameters,
        parameters,
        return_type,
        span.source,
        span.start,
        body.span.start,
    ))
}

#[derive(Clone, Debug, Default)]
pub(super) struct Pass {
    exports: ExportTable,
    units: Vec<Option<Arc<DocumentAnalysis>>>,
}

impl Pass {
    pub(super) fn for_exports(
        &mut self,
        exports: &ExportTable,
        units: &[Unit],
        unit_deps: &[UnitDependencies],
        graph: &ModuleGraph,
        has_prelude: bool,
    ) -> &mut Self {
        if self.exports != *exports {
            let mut changed_keys: HashSet<&str> = HashSet::new();
            for (key, value) in exports {
                if self.exports.get(key) != Some(value) {
                    changed_keys.insert(key.as_str());
                }
            }
            for key in self.exports.keys() {
                if !exports.contains_key(key) {
                    changed_keys.insert(key.as_str());
                }
            }
            let root_changed = changed_keys.contains("");
            for (i, ((source, path, _), deps)) in units.iter().zip(unit_deps).enumerate() {
                if self.units[i].is_none() {
                    continue;
                }
                let is_external_dep = !(has_prelude && i == 0)
                    && graph
                        .module_for_source(*source)
                        .and_then(|module| graph.package_name(module.id))
                        .is_some();
                if root_changed && !is_external_dep {
                    self.units[i] = None;
                    continue;
                }
                let own_path = path.join("::");
                if changed_keys.contains(own_path.as_str())
                    || changed_keys
                        .iter()
                        .any(|k| (!k.is_empty() || !is_external_dep) && deps.depends_on_module(k))
                {
                    self.units[i] = None;
                }
            }
            self.exports.clone_from(exports);
        }
        self
    }

    pub(super) fn analyze(
        cache: Option<&mut Self>,
        index: usize,
        build: impl FnOnce() -> DocumentAnalysis,
    ) -> Cow<'_, DocumentAnalysis> {
        match cache {
            Some(pass) => Cow::Borrowed(pass.units[index].get_or_insert_with(|| Arc::new(build()))),
            None => Cow::Owned(build()),
        }
    }
}
