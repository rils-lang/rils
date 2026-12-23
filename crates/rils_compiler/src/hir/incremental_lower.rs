//! Relocatable per-function incremental HIR/MIR lowering backed by
//! [`crate::incremental::FunctionUnitCache`].

use std::collections::{HashMap, HashSet};

use super::{program::ProgramLowerer, *};
use crate::{
    ast::{Stmt, UseImportKind},
    incremental::{
        CachedMirUnit, Fingerprint128, FunctionSideEffects, FunctionUnitCache,
        INCREMENTAL_COMPILER_SCHEMA_VERSION, IncrementalLoweringStats, LoweredFunction,
        relocate::{
            collect_mir_function_ids, collect_mir_module_slots, collect_mir_source_ids,
            collect_mir_type_ids, relocate_mir_function, uncompact_mir_function_ids,
        },
    },
    mir::{MirFunction, MirProgram},
};

struct PendingCacheEntry {
    fn_key: u128,
    raw_id: FunctionId,
    owned_nested_ids: Vec<FunctionId>,
    side_effects: FunctionSideEffects,
}

/// Per-build symbol & dependency fingerprints used to validate and relocate cached MIR units
/// across edits (including signature edits, function additions, and cold-process restarts).
struct BuildSymbolTable {
    /// Non-generic declared functions & methods: `raw_id -> (canonical_key, sig_hash)`.
    fn_by_id: HashMap<FunctionId, (String, u128)>,
    /// Reverse lookup: `canonical_key -> (raw_id, sig_hash)`.
    fn_by_key: HashMap<String, (FunctionId, u128)>,
    /// Generic templates: `raw_id -> (canonical_key, sig_hash)`.
    template_by_id: HashMap<FunctionId, (String, u128)>,
    /// Reverse lookup: `canonical_key -> (raw_id, sig_hash)`.
    template_by_key: HashMap<String, (FunctionId, u128)>,
    /// Nominal types in `TypeId` order: `type_id -> (canonical_name, def_hash)`.
    type_by_id: Vec<(String, u128)>,
    /// Reverse lookup: `canonical_name -> (type_id, def_hash)`.
    type_by_name: HashMap<String, (TypeId, u128)>,
    /// Sources: `SourceId -> name` and `name -> SourceId`.
    source_by_id: HashMap<SourceId, String>,
    source_by_name: HashMap<String, SourceId>,
}

impl ProgramLowerer {
    pub(super) fn lower_to_mir_with_cache<'p>(
        self,
        units: &[program::ProgramUnit<'p>],
        initializers: impl IntoIterator<Item = (&'p str, &'p Program)>,
        sources: Vec<SourceFile>,
        entry: Option<rils_frontend::DefId>,
        cache: Option<&mut FunctionUnitCache>,
    ) -> Result<(MirProgram, IncrementalLoweringStats), CompileError> {
        let initializers = initializers.into_iter().collect::<Vec<_>>();

        let mut declarations = Vec::new();
        for unit in units {
            declarations.extend(unit.program.statements.iter().filter_map(|statement| {
                let mut declaration = function_declaration(statement)?;
                declaration.qualified_name = qualified_name(&unit.module_path, declaration.name);
                Some((self.functions[&declaration.qualified_name], declaration))
            }));
            collect_nested_function_declarations(
                &unit.program.statements,
                &mut unit.module_path.clone(),
                &self.functions,
                &mut declarations,
            );
            collect_method_declarations(
                &unit.program.statements,
                &mut unit.module_path.clone(),
                &self.methods,
                &mut declarations,
                &self.declaration_types,
            );
        }
        declarations.sort_by_key(|(id, _)| *id);

        let module_bindings =
            module_bindings::ModuleBindings::new(&self.declaration_types, &self.def_map, &sources);
        let generated = GeneratedFunctions {
            module_bindings: Rc::new(RefCell::new(module_bindings)),
            concrete_types: Rc::new(RefCell::new(HashSet::new())),
            callbacks: Rc::new(RefCell::new(HashSet::new())),
            trait_instances: Rc::new(RefCell::new(HashSet::new())),
            templates: Rc::new(
                declarations
                    .iter()
                    .filter(|(_, declaration)| !declaration.generic_parameters.is_empty())
                    .map(|(id, declaration)| (*id, declaration.clone()))
                    .collect(),
            ),
            shared_projections: Rc::new(self.shared_projections.clone()),
            instances: Rc::new(RefCell::new(HashMap::new())),
            native_instances: Rc::new(RefCell::new(HashMap::new())),
            import_instances: Rc::new(RefCell::new(HashMap::new())),
            import_records: Rc::new(RefCell::new(HashMap::new())),
            observer: Rc::new(RefCell::new(None)),
            instance_depth: Rc::new(Cell::new(0)),
            next_id: Rc::new(Cell::new(
                self.methods
                    .values()
                    .map(|method| method.function)
                    .chain(self.functions.values().copied())
                    .max()
                    .unwrap_or(0)
                    + 1,
            )),
            functions: Rc::new(RefCell::new(Vec::new())),
        };

        let make_lowerer = || {
            FunctionLowerer::new(
                &self.functions,
                &self.types,
                &self.type_definitions,
                &self.host_functions,
                &self.host_methods,
                &self.host_contract,
                &self.expression_ids,
                &self.pattern_ids,
                &self.typeck_results,
                &self.def_map,
                &self.declaration_types,
                &self.resolved_definitions,
                &self.trait_callables,
                generated.clone(),
            )
        };

        // Entry function (<script>) is always lowered fresh (fast, initializes module bindings).
        let mut entry_function =
            make_lowerer().lower_entry(initializers.iter().copied(), self.has_module_graph)?;
        if let Some(entry) = entry {
            let function = self
                .resolved_definitions
                .get(&entry)
                .ok_or_else(|| {
                    CompileError::new(
                        "project entry has no lowered function identity",
                        Span::default(),
                    )
                })?
                .function;
            entry_function.statements.push(HirStatement::Expression {
                expression: HirExpression::Call {
                    function,
                    arguments: Vec::new(),
                    span: Span::default(),
                },
                terminated: false,
                span: Span::default(),
            });
            if let Some(Type::Function { return_type, .. }) = self
                .def_map
                .definition(entry)
                .and_then(|definition| definition.inferred_type.as_ref())
            {
                let resolved = self.declaration_types.resolve_canonical(return_type);
                if resolved.is_concrete_type() {
                    entry_function.return_type = resolved;
                }
            }
        }

        let mut lowered: Vec<(FunctionId, LoweredFunction)> =
            Vec::with_capacity(self.functions.len() + 1);
        lowered.push((0, LoweredFunction::Hir(entry_function)));

        let caching_enabled = cache.is_some();
        let symbols = if caching_enabled {
            Some(self.build_symbol_table(&declarations, &sources))
        } else {
            None
        };
        let global_impl_hash = if caching_enabled {
            Some(self.compute_global_trait_impl_hash(&declarations))
        } else {
            None
        };
        let file_scope_hashes = if caching_enabled {
            Some(self.compute_file_scope_hashes(units))
        } else {
            None
        };

        let mut stats = IncrementalLoweringStats::default();
        let mut pending_cache: Vec<PendingCacheEntry> = Vec::new();
        let mut active_keys: HashSet<u128> = HashSet::new();
        let replay_lowerer = make_lowerer();

        for (id, declaration) in declarations {
            if !declaration.generic_parameters.is_empty() {
                continue;
            }
            stats.total_non_generic_functions += 1;

            let fn_key = if let (Some(sym), Some(g_hash), Some(scope_hashes)) = (
                symbols.as_ref(),
                global_impl_hash,
                file_scope_hashes.as_ref(),
            ) {
                let (canonical_key, sig_hash) = sym
                    .fn_by_id
                    .get(&id)
                    .map(|(k, h)| (k.as_str(), *h))
                    .unwrap_or((declaration.qualified_name.as_str(), 0));
                let source_name = sym
                    .source_by_id
                    .get(&declaration.span.source)
                    .map(String::as_str)
                    .unwrap_or("");
                let scope_hash = scope_hashes
                    .get(&declaration.span.source)
                    .copied()
                    .unwrap_or(0);
                let key = compute_function_key(
                    g_hash,
                    scope_hash,
                    canonical_key,
                    sig_hash,
                    &declaration,
                    source_name,
                );
                active_keys.insert(key);
                Some(key)
            } else {
                None
            };

            if let (Some(key), Some(unit_cache), Some(sym)) =
                (fn_key, cache.as_deref(), symbols.as_ref())
                && let Some(unit) = unit_cache.get(key)
                && try_replay_cached_unit(id, unit, &replay_lowerer, &generated, sym, &mut lowered)?
            {
                stats.reused_functions += 1;
                continue;
            }

            // Cache miss (or stale dependency): lower this function fresh and record side effects.
            stats.recompiled_functions += 1;
            let gen_start = generated.functions.borrow().len();
            let shared_before = collect_shared_dynamic_ids(&generated);
            if fn_key.is_some() {
                *generated.observer.borrow_mut() = Some(FunctionSideEffects::default());
            }

            let hir_fn = make_lowerer().lower_function(declaration)?;

            let side_effects = generated.observer.borrow_mut().take().unwrap_or_default();
            lowered.push((id, LoweredFunction::Hir(hir_fn)));

            if let Some(key) = fn_key {
                let shared_after = collect_shared_dynamic_ids(&generated);
                let owned_nested_ids: Vec<FunctionId> = generated.functions.borrow()[gen_start..]
                    .iter()
                    .map(|(nested_id, _)| *nested_id)
                    .filter(|nested_id| {
                        !shared_before.contains(nested_id) && !shared_after.contains(nested_id)
                    })
                    .collect();
                pending_cache.push(PendingCacheEntry {
                    fn_key: key,
                    raw_id: id,
                    owned_nested_ids,
                    side_effects,
                });
            }
        }

        // Complete trait/callback/iterator instantiations (identical to non-incremental path).
        let mut trait_implementations = trait_implementations(&self.methods);
        for unit in units {
            collect_marker_trait_implementations(
                &unit.program.statements,
                &mut unit.module_path.clone(),
                unit.source,
                &mut trait_implementations,
                &self.declaration_types,
            );
        }
        for declaration in self
            .host_contract
            .types()
            .filter(|declaration| declaration.enum_definition.is_some())
        {
            trait_implementations.push(HirTraitImplementation {
                target: declaration.name.clone(),
                trait_name: "Copy".into(),
                source: units
                    .first()
                    .map_or(crate::SourceId::UNKNOWN, |unit| unit.source),
                methods: HashMap::new(),
                generic_methods: Vec::new(),
            });
        }
        let mut iterators = iterator_methods(&self.methods);
        make_lowerer().instantiate_trait_tables(&mut iterators, &mut trait_implementations)?;

        for (id, func) in std::mem::take(&mut *generated.functions.borrow_mut()) {
            lowered.push((id, LoweredFunction::Hir(func)));
        }

        // Snapshot shared dynamic function reverse maps before compaction.
        let reverse_generic: HashMap<FunctionId, (FunctionId, Vec<Type>)> = generated
            .instances
            .borrow()
            .iter()
            .map(|((template_id, args), &fn_id)| (fn_id, (*template_id, args.clone())))
            .collect();
        let reverse_native: HashMap<FunctionId, (String, Type)> = generated
            .native_instances
            .borrow()
            .iter()
            .map(|((sym, sig), &fn_id)| (fn_id, (sym.clone(), sig.clone())))
            .collect();
        let reverse_import: HashMap<FunctionId, (String, FunctionSignature, String, Type)> =
            generated.import_records.borrow().clone();

        let (compacted, compacted_to_raw) =
            function_ids::compact_mixed(lowered, &mut iterators, &mut trait_implementations)?;
        let raw_to_compacted: HashMap<FunctionId, FunctionId> = compacted_to_raw
            .iter()
            .enumerate()
            .map(|(compacted_id, &raw_id)| (raw_id, compacted_id))
            .collect();

        let bindings = generated.module_bindings.borrow();
        let data = bindings.data.clone();

        // Lower freshly lowered HIR functions to MIR while reusing cached MIR functions directly.
        let mir_functions =
            crate::mir::lower_mixed(compacted, &bindings.slots, &self.type_definitions)?;

        // Save newly lowered functions into the relocatable FunctionUnitCache for future builds.
        if let (Some(unit_cache), Some(sym)) = (cache, symbols.as_ref()) {
            for entry in pending_cache {
                let Some(&root_idx) = raw_to_compacted.get(&entry.raw_id) else {
                    continue;
                };
                let mut root_mir = mir_functions[root_idx].clone();
                uncompact_mir_function_ids(&mut root_mir, &compacted_to_raw);

                let mut owned_set: HashSet<FunctionId> = HashSet::new();
                owned_set.insert(entry.raw_id);
                let mut nested_closures = Vec::with_capacity(entry.owned_nested_ids.len());
                for nested_raw_id in entry.owned_nested_ids {
                    if let Some(&nested_idx) = raw_to_compacted.get(&nested_raw_id) {
                        owned_set.insert(nested_raw_id);
                        let mut closure_mir = mir_functions[nested_idx].clone();
                        uncompact_mir_function_ids(&mut closure_mir, &compacted_to_raw);
                        nested_closures.push((nested_raw_id, closure_mir));
                    }
                }

                // Collect every ID space referenced by root_mir + owned nested closures.
                let mut referenced_fns = HashSet::new();
                let mut referenced_types = HashSet::new();
                let mut referenced_slots = HashSet::new();
                let mut referenced_sources = HashSet::new();
                collect_all_unit_refs(
                    &root_mir,
                    &sym.type_by_name,
                    &mut referenced_fns,
                    &mut referenced_types,
                    &mut referenced_slots,
                    &mut referenced_sources,
                );
                for (_, closure_mir) in &nested_closures {
                    collect_all_unit_refs(
                        closure_mir,
                        &sym.type_by_name,
                        &mut referenced_fns,
                        &mut referenced_types,
                        &mut referenced_slots,
                        &mut referenced_sources,
                    );
                }

                let mut direct_call_demands = Vec::new();
                let mut generic_demands = Vec::new();
                let mut native_demands = Vec::new();
                let mut import_demands = Vec::new();
                let mut relocatable = true;

                for ref_id in referenced_fns {
                    if owned_set.contains(&ref_id) {
                        continue;
                    }
                    if let Some((template_id, args)) = reverse_generic.get(&ref_id) {
                        if let Some((tmpl_key, tmpl_hash)) = sym.template_by_id.get(template_id) {
                            generic_demands.push((
                                ref_id,
                                tmpl_key.clone(),
                                *tmpl_hash,
                                args.clone(),
                            ));
                        } else {
                            relocatable = false;
                            break;
                        }
                    } else if let Some((native_sym, sig)) = reverse_native.get(&ref_id) {
                        native_demands.push((ref_id, native_sym.clone(), sig.clone()));
                    } else if let Some((name, declared, cap, sig)) = reverse_import.get(&ref_id) {
                        import_demands.push((
                            ref_id,
                            name.clone(),
                            declared.clone(),
                            cap.clone(),
                            sig.clone(),
                        ));
                    } else if let Some((callee_key, callee_hash)) = sym.fn_by_id.get(&ref_id) {
                        direct_call_demands.push((ref_id, callee_key.clone(), *callee_hash));
                    } else {
                        // Conservative: do not cache a unit referencing an untracked dynamic ID.
                        relocatable = false;
                        break;
                    }
                }
                if !relocatable {
                    continue;
                }

                let mut type_demands = Vec::with_capacity(referenced_types.len());
                for tid in referenced_types {
                    if let Some((name, hash)) = sym.type_by_id.get(tid) {
                        type_demands.push((tid, name.clone(), *hash));
                    } else {
                        relocatable = false;
                        break;
                    }
                }
                if !relocatable {
                    continue;
                }

                let mut module_slot_demands = Vec::with_capacity(referenced_slots.len());
                for slot in referenced_slots {
                    if let Some((slot_key, slot_hash)) = bindings.slot_info(slot) {
                        module_slot_demands.push((slot, slot_key, slot_hash));
                    } else {
                        relocatable = false;
                        break;
                    }
                }
                if !relocatable {
                    continue;
                }

                let mut source_refs = Vec::with_capacity(referenced_sources.len());
                for src_id in referenced_sources {
                    if src_id == SourceId::UNKNOWN {
                        continue;
                    }
                    if let Some(name) = sym.source_by_id.get(&src_id) {
                        source_refs.push((src_id, name.clone()));
                    } else {
                        relocatable = false;
                        break;
                    }
                }
                if !relocatable {
                    continue;
                }

                unit_cache.insert(
                    entry.fn_key,
                    CachedMirUnit {
                        mir_function: root_mir,
                        nested_closures,
                        direct_call_demands,
                        type_demands,
                        module_slot_demands,
                        source_refs,
                        generic_demands,
                        native_demands,
                        import_demands,
                        side_effects: entry.side_effects,
                    },
                );
            }
            unit_cache.prune_if_oversized(&active_keys);
        }

        drop(bindings);

        Ok((
            MirProgram {
                data,
                sources,
                functions: mir_functions,
                types: self.type_definitions,
                iterators,
                trait_implementations,
                entry: 0,
            },
            stats,
        ))
    }

    fn build_symbol_table(
        &self,
        declarations: &[(FunctionId, FunctionDeclaration<'_>)],
        sources: &[SourceFile],
    ) -> BuildSymbolTable {
        let mut fn_by_id = HashMap::with_capacity(declarations.len());
        let mut fn_by_key = HashMap::with_capacity(declarations.len());
        let mut template_by_id = HashMap::new();
        let mut template_by_key = HashMap::new();

        for (id, decl) in declarations {
            let key = canonical_declaration_key(decl);
            let sig_hash = self.hash_declaration_signature(decl);
            if decl.generic_parameters.is_empty() {
                fn_by_id.insert(*id, (key.clone(), sig_hash));
                fn_by_key.insert(key, (*id, sig_hash));
            } else {
                template_by_id.insert(*id, (key.clone(), sig_hash));
                template_by_key.insert(key, (*id, sig_hash));
            }
        }

        let mut type_by_id = Vec::with_capacity(self.type_definitions.len());
        let mut type_by_name = HashMap::with_capacity(self.type_definitions.len());
        for (tid, def) in self.type_definitions.iter().enumerate() {
            let name = match def {
                HirTypeDefinition::Struct { name, .. } | HirTypeDefinition::Enum { name, .. } => {
                    name.clone()
                }
            };
            let mut h = Fingerprint128::new();
            hash_type_definition(&mut h, def);
            let hash = h.finish();
            type_by_id.push((name.clone(), hash));
            type_by_name.insert(name, (tid, hash));
        }

        let source_by_id: HashMap<SourceId, String> =
            sources.iter().map(|s| (s.id, s.name.clone())).collect();
        let source_by_name: HashMap<String, SourceId> =
            sources.iter().map(|s| (s.name.clone(), s.id)).collect();

        BuildSymbolTable {
            fn_by_id,
            fn_by_key,
            template_by_id,
            template_by_key,
            type_by_id,
            type_by_name,
            source_by_id,
            source_by_name,
        }
    }

    fn hash_declaration_signature(&self, decl: &FunctionDeclaration<'_>) -> u128 {
        let mut h = Fingerprint128::new();
        h.write_str(&decl.qualified_name);
        h.write_u8(u8::from(decl.exported));
        hash_generic_params(&mut h, &decl.generic_parameters);
        hash_params(&mut h, decl.parameters);
        h.write_str(&format!("{:?}", decl.return_type));
        h.write_str(&format!("{:?}", decl.self_type));
        h.write_str(&format!("{:?}", decl.trait_type));
        if let Some(def_id) = decl
            .source_method
            .as_ref()
            .and_then(|method| self.def_map.method_resolution(method))
            .or_else(|| self.def_map.resolution(decl.name_span))
            && let Some(def) = self.def_map.definition(def_id)
        {
            h.write_str(&format!("{:?}", def.inferred_type));
        }
        h.finish()
    }

    /// Global fingerprint covering ONLY globally impactful items: schema version, host contract,
    /// host functions, and `impl`/trait method headers (NOT free function lists or IDs).
    fn compute_global_trait_impl_hash(
        &self,
        declarations: &[(FunctionId, FunctionDeclaration<'_>)],
    ) -> u128 {
        let mut h = Fingerprint128::new();
        h.write_u32(INCREMENTAL_COMPILER_SCHEMA_VERSION);
        h.write_str(&self.host_contract.contract_hash());

        // Host function/method aliases.
        let mut host_fns: Vec<(&String, &Vec<HostFunctionDeclaration>)> =
            self.host_functions.iter().collect();
        host_fns.sort_unstable_by_key(|(name, _)| *name);
        h.write_usize(host_fns.len());
        for (name, decls) in host_fns {
            h.write_str(name);
            h.write_usize(decls.len());
            for decl in decls {
                h.write_str(&decl.name);
                h.write_str(&decl.capability);
            }
        }

        // Impl method headers (sorted by deterministic canonical key; NO FunctionId so
        // adding/removing free functions never perturbs this hash).
        let mut method_headers: Vec<(String, u128)> = declarations
            .iter()
            .filter(|(_, decl)| decl.self_type.is_some() || decl.trait_type.is_some())
            .map(|(_, decl)| {
                (
                    canonical_declaration_key(decl),
                    self.hash_declaration_signature(decl),
                )
            })
            .collect();
        method_headers.sort_unstable();
        h.write_usize(method_headers.len());
        for (key, sig_hash) in method_headers {
            h.write_str(&key);
            h.write_u128(sig_hash);
        }

        h.finish()
    }

    /// Per-file scope hash covering `use` imports and local item names declared in each file,
    /// so adding/changing imports or local shadows in file A never invalidates file B.
    fn compute_file_scope_hashes(
        &self,
        units: &[program::ProgramUnit<'_>],
    ) -> HashMap<SourceId, u128> {
        // Precompute a global exported-names hash only for files that contain glob imports (`use *`).
        let mut all_names_hash: Option<u128> = None;
        let mut result = HashMap::new();

        for unit in units {
            let mut has_glob = false;
            let mut h = Fingerprint128::new();
            for seg in &unit.module_path {
                h.write_str(seg);
            }
            hash_unit_scope_stmts(&mut h, &unit.program.statements, &mut has_glob);
            if has_glob {
                let g = *all_names_hash.get_or_insert_with(|| {
                    let mut gh = Fingerprint128::new();
                    let mut names: Vec<&str> = self.functions.keys().map(String::as_str).collect();
                    names.sort_unstable();
                    for name in names {
                        gh.write_str(name);
                    }
                    let mut tnames: Vec<&str> =
                        self.types.names.keys().map(String::as_str).collect();
                    tnames.sort_unstable();
                    for name in tnames {
                        gh.write_str(name);
                    }
                    gh.finish()
                });
                h.write_u128(g);
            }
            let scope_hash = h.finish();
            for stmt in &unit.program.statements {
                let src = stmt.span().source;
                if src != SourceId::UNKNOWN {
                    result.entry(src).or_insert(scope_hash);
                }
            }
        }
        result
    }
}

fn canonical_declaration_key(decl: &FunctionDeclaration<'_>) -> String {
    match (&decl.self_type, &decl.trait_type) {
        (None, None) => format!("fn:{}", decl.qualified_name),
        (Some(self_ty), None) => format!("inherent:{self_ty}::{}", decl.qualified_name),
        (Some(self_ty), Some(trait_ty)) => {
            format!("trait:<{self_ty} as {trait_ty}>::{}", decl.qualified_name)
        }
        (None, Some(trait_ty)) => format!("trait_fn:{trait_ty}::{}", decl.qualified_name),
    }
}

fn hash_unit_scope_stmts(h: &mut Fingerprint128, stmts: &[Stmt], has_glob: &mut bool) {
    for stmt in stmts {
        match stmt {
            Stmt::Use {
                visibility,
                imports,
                ..
            } => {
                h.write_u8(1);
                h.write_str(&format!("{visibility}"));
                h.write_usize(imports.len());
                for imp in imports {
                    if imp.kind == UseImportKind::Glob {
                        *has_glob = true;
                        h.write_u8(2);
                    } else {
                        h.write_u8(1);
                    }
                    h.write_usize(imp.path.len());
                    for seg in &imp.path {
                        h.write_str(seg);
                    }
                    if let Some(alias) = &imp.alias {
                        h.write_u8(1);
                        h.write_str(alias);
                    } else {
                        h.write_u8(0);
                    }
                }
            }
            Stmt::Function { name, .. } => {
                h.write_u8(2);
                h.write_str(name);
            }
            Stmt::Struct { name, .. } => {
                h.write_u8(3);
                h.write_str(name);
            }
            Stmt::Enum { name, .. } => {
                h.write_u8(4);
                h.write_str(name);
            }
            Stmt::TypeAlias { name, target, .. } => {
                h.write_u8(5);
                h.write_str(name);
                h.write_str(&format!("{target:?}"));
            }
            Stmt::Trait { name, .. } => {
                h.write_u8(6);
                h.write_str(name);
            }
            Stmt::Let { pattern, .. } => {
                h.write_u8(7);
                pattern.for_each_binding(&mut |name, _, _| {
                    h.write_str(name);
                });
            }
            Stmt::Module {
                name, statements, ..
            } => {
                h.write_u8(8);
                h.write_str(name);
                if let Some(inner) = statements {
                    hash_unit_scope_stmts(h, inner, has_glob);
                }
            }
            _ => {}
        }
    }
}

fn compute_function_key(
    global_impl_hash: u128,
    file_scope_hash: u128,
    canonical_key: &str,
    sig_hash: u128,
    declaration: &FunctionDeclaration<'_>,
    source_name: &str,
) -> u128 {
    let mut h = Fingerprint128::new();
    h.write_u128(global_impl_hash);
    h.write_u128(file_scope_hash);
    h.write_str(canonical_key);
    h.write_u128(sig_hash);
    h.write_str(source_name);
    h.write_usize(declaration.span.start);
    h.write_usize(declaration.span.end);
    // Normalize the unit's own SourceId in AST Debug output so cold-process builds with
    // shifted SourceId integers still hit the exact same cache key and relocate spans.
    let self_source_tag = format!("SourceId({})", declaration.span.source.0);
    let body_debug = format!("{:?}", declaration.body).replace(&self_source_tag, "SourceId(SELF)");
    h.write_str(&body_debug);
    h.finish()
}

fn collect_all_unit_refs(
    func: &MirFunction,
    type_by_name: &HashMap<String, (TypeId, u128)>,
    fns: &mut HashSet<FunctionId>,
    types: &mut HashSet<TypeId>,
    slots: &mut HashSet<usize>,
    sources: &mut HashSet<SourceId>,
) {
    collect_mir_function_ids(func, fns);
    collect_mir_type_ids(func, types);
    collect_mir_module_slots(func, slots);
    collect_mir_source_ids(func, sources);

    // Also track every declared nominal type appearing in function signatures/locals/registers
    // so changing a struct's fields/Copy invalidates even functions that only pass it through.
    for ty in func
        .parameter_types
        .iter()
        .chain(&func.local_types)
        .chain(&func.register_types)
        .chain(std::iter::once(&func.return_type))
    {
        collect_named_type_ids(ty, type_by_name, types);
    }
}

fn collect_named_type_ids(
    ty: &Type,
    type_by_name: &HashMap<String, (TypeId, u128)>,
    out: &mut HashSet<TypeId>,
) {
    match ty {
        Type::Named { name, arguments } => {
            if let Some(&(tid, _)) = type_by_name.get(name) {
                out.insert(tid);
            }
            for arg in arguments {
                collect_named_type_ids(arg, type_by_name, out);
            }
        }
        Type::Option(inner) | Type::Slice(inner) | Type::Reference { inner, .. } => {
            collect_named_type_ids(inner, type_by_name, out);
        }
        Type::Result(a, b) => {
            collect_named_type_ids(a, type_by_name, out);
            collect_named_type_ids(b, type_by_name, out);
        }
        Type::Tuple(items) => {
            for item in items {
                collect_named_type_ids(item, type_by_name, out);
            }
        }
        Type::Array { element, .. } | Type::ArrayParameter { element, .. } => {
            collect_named_type_ids(element, type_by_name, out);
        }
        Type::Function {
            parameters,
            return_type,
        } => {
            if let Some(params) = parameters {
                for p in params {
                    collect_named_type_ids(p, type_by_name, out);
                }
            }
            collect_named_type_ids(return_type, type_by_name, out);
        }
        Type::Associated {
            base,
            trait_arguments,
            arguments,
            ..
        } => {
            collect_named_type_ids(base, type_by_name, out);
            for a in trait_arguments {
                collect_named_type_ids(a, type_by_name, out);
            }
            for a in arguments {
                collect_named_type_ids(a, type_by_name, out);
            }
        }
        Type::BoundVariable { bounds, .. } => {
            for b in bounds {
                collect_named_type_ids(b, type_by_name, out);
            }
        }
        _ => {}
    }
}

fn collect_shared_dynamic_ids(generated: &GeneratedFunctions<'_>) -> HashSet<FunctionId> {
    let mut ids = HashSet::new();
    ids.extend(generated.instances.borrow().values().copied());
    ids.extend(generated.native_instances.borrow().values().copied());
    ids.extend(generated.import_instances.borrow().values().copied());
    ids
}

/// Validates all recorded dependencies of `unit`. If every dependency is still valid, relocates
/// `FunctionId`, `TypeId`, `module_slot`, and `SourceId`, replays side effects, pushes the unit
/// into `lowered`, and returns `Ok(true)`. Otherwise returns `Ok(false)` without mutating state.
fn try_replay_cached_unit(
    id: FunctionId,
    unit: &CachedMirUnit,
    lowerer: &FunctionLowerer<'_>,
    generated: &GeneratedFunctions<'_>,
    sym: &BuildSymbolTable,
    lowered: &mut Vec<(FunctionId, LoweredFunction)>,
) -> Result<bool, CompileError> {
    // Phase 1: Pure read-only validation of all dependencies before mutating `generated`.
    let mut fn_remap: HashMap<FunctionId, FunctionId> = HashMap::new();
    for (old_id, callee_key, expected_hash) in &unit.direct_call_demands {
        let Some(&(new_id, current_hash)) = sym.fn_by_key.get(callee_key) else {
            return Ok(false);
        };
        if current_hash != *expected_hash {
            return Ok(false);
        }
        if *old_id != new_id {
            fn_remap.insert(*old_id, new_id);
        }
    }

    let mut type_remap: HashMap<TypeId, TypeId> = HashMap::new();
    for (old_tid, type_name, expected_hash) in &unit.type_demands {
        let Some(&(new_tid, current_hash)) = sym.type_by_name.get(type_name) else {
            return Ok(false);
        };
        if current_hash != *expected_hash {
            return Ok(false);
        }
        if *old_tid != new_tid {
            type_remap.insert(*old_tid, new_tid);
        }
    }

    let mut source_remap: HashMap<SourceId, SourceId> = HashMap::new();
    for (old_src, src_name) in &unit.source_refs {
        let Some(&new_src) = sym.source_by_name.get(src_name) else {
            return Ok(false);
        };
        if *old_src != new_src {
            source_remap.insert(*old_src, new_src);
        }
    }

    let mut resolved_templates: Vec<(FunctionId, FunctionId, &[Type])> =
        Vec::with_capacity(unit.generic_demands.len());
    for (old_id, tmpl_key, expected_hash, args) in &unit.generic_demands {
        let Some(&(new_tmpl_id, current_hash)) = sym.template_by_key.get(tmpl_key) else {
            return Ok(false);
        };
        if current_hash != *expected_hash {
            return Ok(false);
        }
        resolved_templates.push((*old_id, new_tmpl_id, args.as_slice()));
    }

    // Validate module slots and build slot_remap.
    let mut slot_remap: HashMap<usize, usize> = HashMap::new();
    {
        let mut bindings = generated.module_bindings.borrow_mut();
        for (old_slot, slot_key, expected_hash) in &unit.module_slot_demands {
            let Some((new_slot, current_hash)) = bindings.ensure_slot_for_key(slot_key) else {
                return Ok(false);
            };
            if current_hash != *expected_hash {
                return Ok(false);
            }
            if *old_slot != new_slot {
                slot_remap.insert(*old_slot, new_slot);
            }
        }
    }

    // Phase 2: All dependencies validated! Replay side effects & instantiate dynamic demands.
    for ty in &unit.side_effects.concrete_types {
        lowerer.remember_concrete_type(ty);
    }
    for req in &unit.side_effects.callbacks {
        generated.callbacks.borrow_mut().insert(req.clone());
    }
    for (target, required) in &unit.side_effects.trait_instances {
        lowerer.remember_trait_instance(target, required);
    }

    for (old_id, new_tmpl_id, type_args) in resolved_templates {
        let new_id = lowerer.instantiate_with_types(new_tmpl_id, type_args, Span::default())?;
        if old_id != new_id {
            fn_remap.insert(old_id, new_id);
        }
    }
    for (old_id, symbol, signature) in &unit.native_demands {
        let new_id = lowerer.ensure_native_function_value(symbol, signature, Span::default())?;
        if *old_id != new_id {
            fn_remap.insert(*old_id, new_id);
        }
    }
    for (old_id, name, declared, capability, signature) in &unit.import_demands {
        let new_id = lowerer.ensure_import_function_value(
            name,
            declared,
            capability,
            signature,
            Span::default(),
        )?;
        if *old_id != new_id {
            fn_remap.insert(*old_id, new_id);
        }
    }

    let mut allocated_closures = Vec::with_capacity(unit.nested_closures.len());
    for (old_id, closure_fn) in &unit.nested_closures {
        let new_id = generated.next_id.get();
        generated.next_id.set(new_id + 1);
        if *old_id != new_id {
            fn_remap.insert(*old_id, new_id);
        }
        allocated_closures.push((new_id, closure_fn.clone()));
    }

    let mut root_fn = unit.mir_function.clone();
    relocate_mir_function(
        &mut root_fn,
        &fn_remap,
        &type_remap,
        &slot_remap,
        &source_remap,
    );
    lowered.push((id, LoweredFunction::CachedMir(root_fn)));

    for (new_id, mut closure_fn) in allocated_closures {
        relocate_mir_function(
            &mut closure_fn,
            &fn_remap,
            &type_remap,
            &slot_remap,
            &source_remap,
        );
        lowered.push((new_id, LoweredFunction::CachedMir(closure_fn)));
    }
    Ok(true)
}

fn hash_generic_params(h: &mut Fingerprint128, params: &[crate::ast::GenericParameter]) {
    h.write_usize(params.len());
    for param in params {
        h.write_u8(u8::from(param.is_const));
        h.write_str(&param.name);
        h.write_usize(param.bounds.len());
        for bound in &param.bounds {
            h.write_str(&format!("{bound:?}"));
        }
        h.write_str(&format!("{:?}", param.default));
    }
}

fn hash_params(h: &mut Fingerprint128, params: &[crate::ast::Parameter]) {
    h.write_usize(params.len());
    for param in params {
        h.write_str(&param.name);
        h.write_u8(u8::from(param.mutable));
        h.write_str(&format!("{:?}", param.type_annotation));
    }
}

fn hash_named_fields(h: &mut Fingerprint128, fields: &[crate::ast::NamedField]) {
    h.write_usize(fields.len());
    for field in fields {
        h.write_str(&field.name);
        h.write_str(&format!("{:?}", field.type_annotation));
    }
}

fn hash_type_definition(h: &mut Fingerprint128, def: &HirTypeDefinition) {
    match def {
        HirTypeDefinition::Struct {
            name,
            opaque_native,
            generic_parameters,
            fields,
        } => {
            h.write_u8(1);
            h.write_str(name);
            h.write_u8(u8::from(*opaque_native));
            hash_generic_params(h, generic_parameters);
            hash_named_fields(h, fields);
        }
        HirTypeDefinition::Enum {
            name,
            generic_parameters,
            variants,
        } => {
            h.write_u8(2);
            h.write_str(name);
            hash_generic_params(h, generic_parameters);
            h.write_usize(variants.len());
            for variant in variants {
                match variant {
                    crate::ast::EnumVariant::Unit { name, .. } => {
                        h.write_u8(1);
                        h.write_str(name);
                    }
                    crate::ast::EnumVariant::Tuple { name, fields, .. } => {
                        h.write_u8(2);
                        h.write_str(name);
                        h.write_usize(fields.len());
                        for ty in fields {
                            h.write_str(&format!("{ty:?}"));
                        }
                    }
                    crate::ast::EnumVariant::Record { name, fields, .. } => {
                        h.write_u8(3);
                        h.write_str(name);
                        hash_named_fields(h, fields);
                    }
                }
            }
        }
    }
}
