//! Incremental per-function HIR/MIR lowering backed by [`crate::incremental::FunctionUnitCache`].

use std::collections::{HashMap, HashSet};

use super::{program::ProgramLowerer, *};
use crate::{
    incremental::{
        CachedMirUnit, Fingerprint128, FunctionSideEffects, FunctionUnitCache,
        INCREMENTAL_COMPILER_SCHEMA_VERSION, IncrementalLoweringStats, LoweredFunction,
        collect_mir_function_ids, remap_mir_function_ids_partial, uncompact_mir_function_ids,
    },
    mir::MirProgram,
};

struct PendingCacheEntry {
    fn_key: u128,
    raw_id: FunctionId,
    owned_nested_ids: Vec<FunctionId>,
    side_effects: FunctionSideEffects,
}

impl ProgramLowerer {
    pub(super) fn lower_to_mir_with_cache<'p>(
        self,
        units: &[program::ProgramUnit<'p>],
        initializers: impl IntoIterator<Item = (&'p str, &'p Program)>,
        sources: Vec<SourceFile>,
        entry: Option<rils_frontend::DefId>,
        mut cache: Option<&mut FunctionUnitCache>,
    ) -> Result<(MirProgram, IncrementalLoweringStats), CompileError> {
        let initializers = initializers.into_iter().collect::<Vec<_>>();
        for unit in units {
            program::reject_unchecked_callable_bounds(&unit.program.statements)?;
        }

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
            module_bindings::ModuleBindings::new(&self.declaration_types, &self.def_map);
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
                &self.typeck_results,
                &self.def_map,
                &self.declaration_types,
                &self.resolved_definitions,
                &self.trait_callables,
                generated.clone(),
            )
        };

        // Entry function (<script>) is always lowered fresh (fast, initializes module bindings).
        let mut entry_function = make_lowerer().lower_entry(initializers.iter().copied())?;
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

        let source_names: HashMap<SourceId, &str> = sources
            .iter()
            .map(|file| (file.id, file.name.as_str()))
            .collect();

        let interface_hash = if let Some(unit_cache) = cache.as_deref_mut() {
            let hash = self.compute_interface_hash(&declarations, &generated);
            unit_cache.begin_build(hash);
            Some(hash)
        } else {
            None
        };

        let mut stats = IncrementalLoweringStats::default();
        let mut pending_cache: Vec<PendingCacheEntry> = Vec::new();
        let replay_lowerer = make_lowerer();

        for (id, declaration) in declarations {
            if !declaration.generic_parameters.is_empty() {
                continue;
            }
            stats.total_non_generic_functions += 1;

            let fn_key = interface_hash.map(|ih| {
                compute_function_key(
                    ih,
                    id,
                    &declaration,
                    source_names
                        .get(&declaration.span.source)
                        .copied()
                        .unwrap_or(""),
                )
            });

            if let (Some(key), Some(unit_cache)) = (fn_key, cache.as_deref())
                && let Some(unit) = unit_cache.get(key)
            {
                stats.reused_functions += 1;
                replay_cached_unit(id, unit, &replay_lowerer, &generated, &mut lowered)?;
                continue;
            }

            stats.recompiled_functions += 1;
            let tracking = fn_key.is_some();
            let prev_gen_len = generated.functions.borrow().len();
            let prev_slots_len = generated.module_bindings.borrow().slots.len();
            let prev_dynamic_ids: HashSet<FunctionId> = if tracking {
                collect_shared_dynamic_ids(&generated)
            } else {
                HashSet::new()
            };
            if tracking {
                *generated.observer.borrow_mut() = Some(FunctionSideEffects::default());
            }

            let hir_result = make_lowerer().lower_function(declaration);
            let side_effects = if tracking {
                generated.observer.borrow_mut().take().unwrap_or_default()
            } else {
                FunctionSideEffects::default()
            };
            let hir_fn = hir_result?;

            if let Some(key) = fn_key
                && generated.module_bindings.borrow().slots.len() == prev_slots_len
            {
                let cur_dynamic_ids = collect_shared_dynamic_ids(&generated);
                let owned_nested_ids = generated
                    .functions
                    .borrow()
                    .iter()
                    .skip(prev_gen_len)
                    .map(|(fid, _)| *fid)
                    .filter(|fid| !cur_dynamic_ids.contains(fid) && !prev_dynamic_ids.contains(fid))
                    .collect();
                pending_cache.push(PendingCacheEntry {
                    fn_key: key,
                    raw_id: id,
                    owned_nested_ids,
                    side_effects,
                });
            }

            lowered.push((id, LoweredFunction::Hir(hir_fn)));
        }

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
        let registry_lowerer = make_lowerer();
        registry_lowerer.instantiate_trait_tables(&mut iterators, &mut trait_implementations)?;

        {
            let mut generated_functions = generated.functions.borrow_mut();
            generated_functions.sort_by_key(|(id, _)| *id);
            lowered.extend(
                generated_functions
                    .drain(..)
                    .map(|(id, f)| (id, LoweredFunction::Hir(f))),
            );
        }

        let (compacted, dense_to_raw) =
            function_ids::compact_mixed(lowered, &mut iterators, &mut trait_implementations)?;
        let data = std::mem::take(&mut generated.module_bindings.borrow_mut().data);
        let module_slots = std::mem::take(&mut generated.module_bindings.borrow_mut().slots);

        let mir_functions =
            crate::mir::lower_mixed(compacted, &module_slots, &self.type_definitions)?;

        if let Some(unit_cache) = cache
            && !pending_cache.is_empty()
        {
            let raw_to_dense: HashMap<FunctionId, usize> = dense_to_raw
                .iter()
                .enumerate()
                .map(|(dense, &raw)| (raw, dense))
                .collect();
            let rev_instances: HashMap<FunctionId, (FunctionId, Vec<Type>)> = generated
                .instances
                .borrow()
                .iter()
                .map(|((tpl, args), &fid)| (fid, (*tpl, args.clone())))
                .collect();
            let rev_natives: HashMap<FunctionId, (&'static str, Type)> = generated
                .native_instances
                .borrow()
                .iter()
                .map(|((sym, sig), &fid)| (fid, (*sym, sig.clone())))
                .collect();
            let rev_imports = generated.import_records.borrow();

            for entry in pending_cache {
                let Some(&dense_idx) = raw_to_dense.get(&entry.raw_id) else {
                    continue;
                };
                let mut root_mir = mir_functions[dense_idx].clone();
                uncompact_mir_function_ids(&mut root_mir, &dense_to_raw);

                let mut nested_closures = Vec::with_capacity(entry.owned_nested_ids.len());
                for &nested_raw in &entry.owned_nested_ids {
                    if let Some(&nested_dense) = raw_to_dense.get(&nested_raw) {
                        let mut nested_mir = mir_functions[nested_dense].clone();
                        uncompact_mir_function_ids(&mut nested_mir, &dense_to_raw);
                        nested_closures.push((nested_raw, nested_mir));
                    }
                }

                let mut referenced = HashSet::new();
                collect_mir_function_ids(&root_mir, &mut referenced);
                for (_, nested) in &nested_closures {
                    collect_mir_function_ids(nested, &mut referenced);
                }

                let mut generic_demands = Vec::new();
                let mut native_demands = Vec::new();
                let mut import_demands = Vec::new();
                let mut sorted_refs: Vec<FunctionId> = referenced.into_iter().collect();
                sorted_refs.sort_unstable();
                for fid in sorted_refs {
                    if let Some((tpl, args)) = rev_instances.get(&fid) {
                        generic_demands.push((fid, *tpl, args.clone()));
                    } else if let Some((sym, sig)) = rev_natives.get(&fid) {
                        native_demands.push((fid, *sym, sig.clone()));
                    } else if let Some((name, declared, cap, sig)) = rev_imports.get(&fid) {
                        import_demands.push((
                            fid,
                            name.clone(),
                            declared.clone(),
                            cap.clone(),
                            sig.clone(),
                        ));
                    }
                }

                unit_cache.insert(
                    entry.fn_key,
                    CachedMirUnit {
                        mir_function: root_mir,
                        nested_closures,
                        generic_demands,
                        native_demands,
                        import_demands,
                        side_effects: entry.side_effects,
                    },
                );
            }
        }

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

    fn compute_interface_hash(
        &self,
        declarations: &[(FunctionId, FunctionDeclaration<'_>)],
        generated: &GeneratedFunctions<'_>,
    ) -> u128 {
        let mut h = Fingerprint128::new();
        h.write_u32(INCREMENTAL_COMPILER_SCHEMA_VERSION);
        h.write_str(&self.host_contract.contract_hash());

        // Types in exact TypeId order (span-free so unrelated edits don't bust the interface hash).
        h.write_usize(self.type_definitions.len());
        for def in &self.type_definitions {
            hash_type_definition(&mut h, def);
        }

        // All function/method headers & resolved signatures (span-free).
        h.write_usize(declarations.len());
        for (id, decl) in declarations {
            h.write_usize(*id);
            h.write_str(&decl.qualified_name);
            h.write_u8(u8::from(decl.exported));
            hash_generic_params(&mut h, &decl.generic_parameters);
            hash_params(&mut h, decl.parameters);
            h.write_str(&format!("{:?}", decl.return_type));
            h.write_str(&format!("{:?}", decl.self_type));
            h.write_str(&format!("{:?}", decl.trait_type));
            if let Some(def_id) = self.def_map.resolution(decl.name_span)
                && let Some(def) = self.def_map.definition(def_id)
            {
                h.write_str(&format!("{:?}", def.inferred_type));
            }
            // Note: generic template bodies are always re-monomorphized on demand during
            // `replay_cached_unit` via `generic_demands`, so editing a generic body updates
            // every instantiation without invalidating unrelated cached callers.
        }

        // Function & method lookup maps (including `use` aliases).
        let mut fns: Vec<(&String, &FunctionId)> = self.functions.iter().collect();
        fns.sort_unstable_by_key(|(name, _)| *name);
        h.write_usize(fns.len());
        for (name, id) in fns {
            h.write_str(name);
            h.write_usize(*id);
        }

        let mut methods: Vec<(&String, &MethodInfo)> = self.methods.iter().collect();
        methods.sort_unstable_by_key(|(name, _)| *name);
        h.write_usize(methods.len());
        for (name, info) in methods {
            h.write_str(name);
            h.write_usize(info.function);
            h.write_str(&format!("{:?}", info.receiver));
        }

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

        // Module `const`/`static` data slots and `entry` module_slots snapshot.
        let bindings = generated.module_bindings.borrow();
        h.write_usize(bindings.data.len());
        for slot in &bindings.data {
            h.write_str(&format!("{slot:?}"));
        }
        let mut slots: Vec<(String, usize)> = bindings
            .slots
            .iter()
            .map(|(def_id, &slot)| (format!("{def_id:?}"), slot))
            .collect();
        slots.sort_unstable();
        h.write_usize(slots.len());
        for (def_key, slot) in slots {
            h.write_str(&def_key);
            h.write_usize(slot);
        }

        h.finish()
    }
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

fn compute_function_key(
    interface_hash: u128,
    id: FunctionId,
    declaration: &FunctionDeclaration<'_>,
    source_name: &str,
) -> u128 {
    let mut h = Fingerprint128::new();
    h.write_u128(interface_hash);
    h.write_usize(id);
    h.write_str(&declaration.qualified_name);
    h.write_str(source_name);
    h.write_str(&format!("{:?}", declaration.span.source));
    h.write_usize(declaration.span.start);
    h.write_usize(declaration.span.end);
    h.write_str(&format!("{:?}", declaration.body));
    h.finish()
}

fn collect_shared_dynamic_ids(generated: &GeneratedFunctions<'_>) -> HashSet<FunctionId> {
    let mut ids = HashSet::new();
    ids.extend(generated.instances.borrow().values().copied());
    ids.extend(generated.native_instances.borrow().values().copied());
    ids.extend(generated.import_instances.borrow().values().copied());
    ids
}

fn replay_cached_unit(
    id: FunctionId,
    unit: &CachedMirUnit,
    lowerer: &FunctionLowerer<'_>,
    generated: &GeneratedFunctions<'_>,
    lowered: &mut Vec<(FunctionId, LoweredFunction)>,
) -> Result<(), CompileError> {
    for ty in &unit.side_effects.concrete_types {
        lowerer.remember_concrete_type(ty);
    }
    for req in &unit.side_effects.callbacks {
        generated.callbacks.borrow_mut().insert(req.clone());
    }
    for (target, required) in &unit.side_effects.trait_instances {
        lowerer.remember_trait_instance(target, required);
    }

    let mut local_remap: HashMap<FunctionId, FunctionId> = HashMap::new();
    for (old_id, template_id, type_args) in &unit.generic_demands {
        let new_id = lowerer.instantiate_with_types(*template_id, type_args, Span::default())?;
        if *old_id != new_id {
            local_remap.insert(*old_id, new_id);
        }
    }
    for (old_id, symbol, signature) in &unit.native_demands {
        let new_id = lowerer.ensure_native_function_value(symbol, signature, Span::default())?;
        if *old_id != new_id {
            local_remap.insert(*old_id, new_id);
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
            local_remap.insert(*old_id, new_id);
        }
    }

    let mut allocated_closures = Vec::with_capacity(unit.nested_closures.len());
    for (old_id, closure_fn) in &unit.nested_closures {
        let new_id = generated.next_id.get();
        generated.next_id.set(new_id + 1);
        if *old_id != new_id {
            local_remap.insert(*old_id, new_id);
        }
        allocated_closures.push((new_id, closure_fn.clone()));
    }

    let mut root_fn = unit.mir_function.clone();
    remap_mir_function_ids_partial(&mut root_fn, &local_remap);
    lowered.push((id, LoweredFunction::CachedMir(root_fn)));

    for (new_id, mut closure_fn) in allocated_closures {
        remap_mir_function_ids_partial(&mut closure_fn, &local_remap);
        lowered.push((new_id, LoweredFunction::CachedMir(closure_fn)));
    }
    Ok(())
}
