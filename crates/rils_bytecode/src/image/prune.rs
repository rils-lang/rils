//! Reachability-based bytecode tree shaking (`BytecodeModule::prune`).
//!
//! Compacts functions, nominal types, static data slots, host imports, native imports,
//! trait implementations, iterator registrations, and source tables without changing the
//! `.rilsbc` v9 disk format, and re-runs the full bytecode verifier on the pruned image.

use std::collections::{HashMap, HashSet, VecDeque};

use super::*;

/// Root selection strategy for bytecode tree shaking.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PruneMode {
    /// Library and host multi-entry mode: retains `entry`, every exported `pub fn`, and
    /// any explicitly listed `keep_traits`, pruning only unreachable private functions,
    /// modules, types, data slots, imports, and sources.
    #[default]
    Library,
    /// Closed-world executable mode: retains only `entry`, functions explicitly listed in
    /// `keep_exports`, and trait implementations matching `keep_traits`, pruning all other
    /// unreachable functions (including unused `pub fn`s), types, data slots, imports, and
    /// sources.
    Executable,
}

/// Configuration for [`BytecodeModule::prune`] and [`BytecodeModule::prune_with_stats`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PruneOptions {
    /// Root selection strategy (`Library` vs `Executable`).
    pub mode: PruneMode,
    /// Exported function names to keep as roots (used with [`PruneMode::Executable`], and
    /// validated against the module's exported functions in all modes).
    pub keep_exports: Vec<String>,
    /// Trait names whose implementations should always be kept as host-discoverable roots
    /// (for example, a lifecycle trait queried via `BytecodeModule::trait_implementations`).
    pub keep_traits: Vec<String>,
}

impl PruneOptions {
    /// Library/host multi-entry pruning options (`entry` + all `pub fn`).
    pub fn library() -> Self {
        Self {
            mode: PruneMode::Library,
            keep_exports: Vec::new(),
            keep_traits: Vec::new(),
        }
    }

    /// Closed-world executable pruning options (`entry` only unless exports/traits are added).
    pub fn executable() -> Self {
        Self {
            mode: PruneMode::Executable,
            keep_exports: Vec::new(),
            keep_traits: Vec::new(),
        }
    }

    /// Adds a single exported function name to the root whitelist.
    pub fn with_keep_export(mut self, name: impl Into<String>) -> Self {
        self.keep_exports.push(name.into());
        self
    }

    /// Adds multiple exported function names to the root whitelist.
    pub fn with_keep_exports<I, S>(mut self, names: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.keep_exports.extend(names.into_iter().map(Into::into));
        self
    }

    /// Adds a trait name whose implementations should be retained as host-discoverable roots.
    pub fn with_keep_trait(mut self, trait_name: impl Into<String>) -> Self {
        self.keep_traits.push(trait_name.into());
        self
    }

    /// Adds multiple trait names whose implementations should be retained as roots.
    pub fn with_keep_traits<I, S>(mut self, traits: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.keep_traits.extend(traits.into_iter().map(Into::into));
        self
    }
}

/// Before/after table sizes reported by [`BytecodeModule::prune_with_stats`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PruneStats {
    pub functions_before: usize,
    pub functions_after: usize,
    pub types_before: usize,
    pub types_after: usize,
    pub data_slots_before: usize,
    pub data_slots_after: usize,
    pub imports_before: usize,
    pub imports_after: usize,
    pub native_imports_before: usize,
    pub native_imports_after: usize,
    pub trait_impls_before: usize,
    pub trait_impls_after: usize,
    pub iterators_before: usize,
    pub iterators_after: usize,
    pub sources_before: usize,
    pub sources_after: usize,
}

impl BytecodeModule {
    /// Returns a tree-shaken copy of this module with unreachable items removed and indices
    /// compacted, validated through the full bytecode verifier.
    pub fn prune(&self, options: &PruneOptions) -> Result<Self, BytecodeError> {
        self.prune_with_stats(options).map(|(module, _)| module)
    }

    /// Same as [`BytecodeModule::prune`], also returning before/after table counts.
    pub fn prune_with_stats(
        &self,
        options: &PruneOptions,
    ) -> Result<(Self, PruneStats), BytecodeError> {
        self.verify()?;

        let mut pruner = Reachability::new(self);
        pruner.seed_roots(options)?;
        pruner.propagate();
        let (pruned, stats) = pruner.compact();
        let verified = pruned.verify_and_link()?;
        Ok((verified, stats))
    }
}

struct Reachability<'a> {
    module: &'a BytecodeModule,
    type_name_to_id: HashMap<&'a str, usize>,
    trait_target_types: Vec<Vec<usize>>,
    iterator_entries: Vec<(&'a str, &'a BytecodeIteratorMethods, Vec<usize>)>,

    live_functions: Vec<bool>,
    live_types: Vec<bool>,
    live_data: Vec<bool>,
    live_imports: Vec<bool>,
    live_native_imports: Vec<bool>,
    live_traits: Vec<bool>,
    live_iterators: Vec<bool>,

    fn_queue: VecDeque<usize>,
    type_queue: VecDeque<usize>,
    import_queue: VecDeque<usize>,
    native_import_queue: VecDeque<usize>,
    data_queue: VecDeque<usize>,
}

impl<'a> Reachability<'a> {
    fn new(module: &'a BytecodeModule) -> Self {
        let mut type_name_to_id = HashMap::with_capacity(module.types.len());
        for (idx, ty) in module.types.iter().enumerate() {
            let name = match ty {
                RuntimeType::Struct(s) => s.name.as_str(),
                RuntimeType::Enum(e) => e.name.as_str(),
            };
            type_name_to_id.insert(name, idx);
        }

        let trait_target_types = module
            .trait_implementations
            .iter()
            .map(|imp| extract_target_type_ids(&imp.target, &type_name_to_id))
            .collect();

        let iterator_entries = module
            .iterators
            .iter()
            .map(|(target, methods)| {
                let ids = extract_target_type_ids(target, &type_name_to_id);
                (target.as_str(), methods, ids)
            })
            .collect();

        Self {
            module,
            type_name_to_id,
            trait_target_types,
            iterator_entries,
            live_functions: vec![false; module.functions.len()],
            live_types: vec![false; module.types.len()],
            live_data: vec![false; module.data.len()],
            live_imports: vec![false; module.imports.len()],
            live_native_imports: vec![false; module.native_imports.len()],
            live_traits: vec![false; module.trait_implementations.len()],
            live_iterators: vec![false; module.iterators.len()],
            fn_queue: VecDeque::new(),
            type_queue: VecDeque::new(),
            import_queue: VecDeque::new(),
            native_import_queue: VecDeque::new(),
            data_queue: VecDeque::new(),
        }
    }

    fn seed_roots(&mut self, options: &PruneOptions) -> Result<(), BytecodeError> {
        // Entry function is always required by the bytecode verifier.
        self.mark_function(self.module.entry);

        // Validate every explicitly requested keep_export regardless of mode so typos fail loudly.
        for name in &options.keep_exports {
            let Some(index) = self
                .module
                .functions
                .iter()
                .position(|function| function.exported && function.name == *name)
            else {
                return Err(BytecodeError::new(
                    format!("`--keep-export` `{name}` does not match any exported function"),
                    Span::default(),
                ));
            };
            self.mark_function(index);
        }

        if options.mode == PruneMode::Library {
            for (index, function) in self.module.functions.iter().enumerate() {
                if function.exported {
                    self.mark_function(index);
                }
            }
        }

        if !options.keep_traits.is_empty() {
            for idx in 0..self.module.trait_implementations.len() {
                let trait_name = &self.module.trait_implementations[idx].trait_name;
                if options
                    .keep_traits
                    .iter()
                    .any(|wanted| trait_name_matches(trait_name, wanted))
                {
                    self.mark_trait(idx, true);
                }
            }
        }

        Ok(())
    }

    fn mark_function(&mut self, index: usize) {
        if let Some(slot) = self.live_functions.get_mut(index)
            && !*slot
        {
            *slot = true;
            self.fn_queue.push_back(index);
        }
    }

    fn mark_type(&mut self, index: usize) {
        if let Some(slot) = self.live_types.get_mut(index)
            && !*slot
        {
            *slot = true;
            self.type_queue.push_back(index);
        }
    }

    fn mark_import(&mut self, index: usize) {
        if let Some(slot) = self.live_imports.get_mut(index)
            && !*slot
        {
            *slot = true;
            self.import_queue.push_back(index);
        }
    }

    fn mark_native_import(&mut self, index: usize) {
        if let Some(slot) = self.live_native_imports.get_mut(index)
            && !*slot
        {
            *slot = true;
            self.native_import_queue.push_back(index);
        }
    }

    fn mark_data(&mut self, slot_index: usize) {
        if slot_index < self.live_data.len() && !self.live_data[slot_index] {
            self.live_data[slot_index] = true;
            self.data_queue.push_back(slot_index);
        }
    }

    fn mark_trait(&mut self, idx: usize, mark_target_types: bool) {
        if self.live_traits[idx] {
            return;
        }
        self.live_traits[idx] = true;
        if mark_target_types {
            let ids = self.trait_target_types[idx].clone();
            for type_id in ids {
                self.mark_type(type_id);
            }
        }
        let imp = &self.module.trait_implementations[idx];
        for &fn_id in imp.methods.values() {
            self.mark_function(fn_id);
        }
        for &(_, fn_id) in &imp.generic_methods {
            self.mark_function(fn_id);
        }
    }

    fn mark_iterator(&mut self, idx: usize) {
        if self.live_iterators[idx] {
            return;
        }
        self.live_iterators[idx] = true;
        let (_, methods, _) = self.iterator_entries[idx];
        if let Some(fn_id) = methods.into_iter {
            self.mark_function(fn_id);
        }
        if let Some(fn_id) = methods.next {
            self.mark_function(fn_id);
        }
    }

    fn mark_type_refs(&mut self, ty: &Type) {
        match ty {
            Type::Named { name, arguments } => {
                if let Some(&id) = self.type_name_to_id.get(name.as_str()) {
                    self.mark_type(id);
                }
                for arg in arguments {
                    self.mark_type_refs(arg);
                }
            }
            Type::Tuple(elements) => {
                for element in elements {
                    self.mark_type_refs(element);
                }
            }
            Type::Reference { inner, .. }
            | Type::Array { element: inner, .. }
            | Type::ArrayParameter { element: inner, .. }
            | Type::Slice(inner) => self.mark_type_refs(inner),
            Type::Option(inner) => {
                for builtin_name in ["Option", "core::option::Option"] {
                    if let Some(&id) = self.type_name_to_id.get(builtin_name) {
                        self.mark_type(id);
                    }
                }
                self.mark_type_refs(inner);
            }
            Type::Result(ok, err) => {
                for builtin_name in ["Result", "core::result::Result"] {
                    if let Some(&id) = self.type_name_to_id.get(builtin_name) {
                        self.mark_type(id);
                    }
                }
                self.mark_type_refs(ok);
                self.mark_type_refs(err);
            }
            Type::Function {
                parameters,
                return_type,
            } => {
                if let Some(params) = parameters {
                    for param in params {
                        self.mark_type_refs(param);
                    }
                }
                self.mark_type_refs(return_type);
            }
            Type::BoundVariable { bounds, .. } => {
                for bound in bounds {
                    self.mark_type_refs(bound);
                }
            }
            Type::Associated {
                base,
                trait_arguments,
                arguments,
                ..
            } => {
                self.mark_type_refs(base);
                for arg in trait_arguments {
                    self.mark_type_refs(arg);
                }
                for arg in arguments {
                    self.mark_type_refs(arg);
                }
            }
            _ => {}
        }
    }

    fn mark_signature_refs(&mut self, signature: &FunctionSignature) {
        if let Some(params) = &signature.parameters {
            for param in params {
                self.mark_type_refs(param);
            }
        }
        self.mark_type_refs(&signature.return_type);
    }

    fn propagate(&mut self) {
        loop {
            let mut progressed = false;

            while let Some(fn_id) = self.fn_queue.pop_front() {
                progressed = true;
                let function = &self.module.functions[fn_id];
                for ty in &function.register_types {
                    self.mark_type_refs(ty);
                }
                for ty in &function.local_types {
                    self.mark_type_refs(ty);
                }
                for ty in &function.parameter_types {
                    self.mark_type_refs(ty);
                }
                self.mark_type_refs(&function.return_type);

                for spanned in &function.instructions {
                    self.scan_instruction(&spanned.instruction);
                }
            }

            while let Some(type_id) = self.type_queue.pop_front() {
                progressed = true;
                match &self.module.types[type_id] {
                    RuntimeType::Struct(def) => {
                        for param in &def.generic_parameters {
                            for bound in &param.bounds {
                                self.mark_type_refs(bound);
                            }
                            if let Some(default) = &param.default {
                                self.mark_type_refs(default);
                            }
                        }
                        for field in &def.fields {
                            self.mark_type_refs(&field.type_annotation);
                        }
                    }
                    RuntimeType::Enum(def) => {
                        for param in &def.generic_parameters {
                            for bound in &param.bounds {
                                self.mark_type_refs(bound);
                            }
                            if let Some(default) = &param.default {
                                self.mark_type_refs(default);
                            }
                        }
                        for variant in &def.variants {
                            match variant {
                                crate::ast::EnumVariant::Unit { .. } => {}
                                crate::ast::EnumVariant::Tuple { fields, .. } => {
                                    for field in fields {
                                        self.mark_type_refs(field);
                                    }
                                }
                                crate::ast::EnumVariant::Record { fields, .. } => {
                                    for field in fields {
                                        self.mark_type_refs(&field.type_annotation);
                                    }
                                }
                            }
                        }
                    }
                }
            }

            while let Some(import_id) = self.import_queue.pop_front() {
                progressed = true;
                self.mark_signature_refs(&self.module.imports[import_id].signature);
            }

            while let Some(native_id) = self.native_import_queue.pop_front() {
                progressed = true;
                self.mark_signature_refs(&self.module.native_imports[native_id].signature);
            }

            while let Some(slot_id) = self.data_queue.pop_front() {
                progressed = true;
                self.mark_type_refs(&self.module.data[slot_id].ty);
            }

            // Activate trait implementations whose target types are all reachable (or built-in
            // targets whose method functions are already reachable).
            for idx in 0..self.module.trait_implementations.len() {
                if self.live_traits[idx] {
                    continue;
                }
                let target_ids = &self.trait_target_types[idx];
                let should_activate = if !target_ids.is_empty() {
                    target_ids.iter().all(|&id| self.live_types[id])
                } else {
                    let imp = &self.module.trait_implementations[idx];
                    imp.methods.values().any(|&f| self.live_functions[f])
                        || imp
                            .generic_methods
                            .iter()
                            .any(|&(_, f)| self.live_functions[f])
                };
                if should_activate {
                    self.mark_trait(idx, false);
                    progressed = true;
                }
            }

            // Activate custom iterator entries whose target types are all reachable (or whose
            // iterator methods are already directly reachable).
            for idx in 0..self.iterator_entries.len() {
                if self.live_iterators[idx] {
                    continue;
                }
                let (_, methods, ref target_ids) = self.iterator_entries[idx];
                let should_activate = if !target_ids.is_empty() {
                    target_ids.iter().all(|&id| self.live_types[id])
                } else {
                    methods.into_iter.is_some_and(|f| self.live_functions[f])
                        || methods.next.is_some_and(|f| self.live_functions[f])
                };
                if should_activate {
                    self.mark_iterator(idx);
                    progressed = true;
                }
            }

            if !progressed {
                break;
            }
        }
    }

    fn scan_instruction(&mut self, instruction: &Instruction) {
        match instruction {
            Instruction::Call { function, .. }
            | Instruction::LoadFunction { function, .. }
            | Instruction::BindMethod { function, .. }
            | Instruction::CreateClosure { function, .. } => self.mark_function(*function),
            Instruction::CallImport { import, .. } => self.mark_import(*import),
            Instruction::CallNative { import, .. } => self.mark_native_import(*import),
            Instruction::Construct {
                type_id, arguments, ..
            } => {
                self.mark_type(*type_id);
                for arg in arguments {
                    self.mark_type_refs(arg);
                }
            }
            Instruction::ReadTag { type_id, .. } | Instruction::ProjectField { type_id, .. } => {
                self.mark_type(*type_id);
            }
            Instruction::TakePlace { place, .. }
            | Instruction::BorrowPlace { place, .. }
            | Instruction::StorePlace { place, .. } => {
                for projection in &place.projections {
                    if let BytecodeProjection::RecordField { type_id, .. } = projection {
                        self.mark_type(*type_id);
                    }
                }
            }
            Instruction::BuildTuple { expected, .. }
            | Instruction::BuildArray { expected, .. }
            | Instruction::BuildRepeatArray { expected, .. } => self.mark_type_refs(expected),
            Instruction::BuildOptionNone { item_type, .. }
            | Instruction::BuildOptionSome { item_type, .. } => self.mark_type_refs(item_type),
            Instruction::BuildResultOk { result_type, .. }
            | Instruction::BuildResultErr { result_type, .. } => self.mark_type_refs(result_type),
            Instruction::BindModuleLocal { slot, .. } => self.mark_data(*slot),
            Instruction::InitLocal {
                module_slot: Some(slot),
                ..
            } => self.mark_data(*slot),
            _ => {}
        }
    }

    fn compact(self) -> (BytecodeModule, PruneStats) {
        let old_data_len = self.module.data.len();

        let (data, data_remap) = compact_vec(&self.module.data, &self.live_data);
        let new_data_len = data.len();
        let (types, type_remap) = compact_vec(&self.module.types, &self.live_types);
        let (imports, import_remap) = compact_vec(&self.module.imports, &self.live_imports);
        let (native_imports, native_remap) =
            compact_vec(&self.module.native_imports, &self.live_native_imports);

        let mut func_remap = vec![None; self.module.functions.len()];
        let mut new_functions = Vec::new();
        for (old_idx, &keep) in self.live_functions.iter().enumerate() {
            if keep {
                func_remap[old_idx] = Some(new_functions.len());
                new_functions.push(self.module.functions[old_idx].clone());
            }
        }

        let remap_slot = |slot: usize| -> usize {
            if slot < old_data_len {
                data_remap[slot].expect("reachable static data slot")
            } else {
                new_data_len + (slot - old_data_len)
            }
        };

        for function in &mut new_functions {
            for spanned in &mut function.instructions {
                remap_instruction(
                    &mut spanned.instruction,
                    &func_remap,
                    &type_remap,
                    &import_remap,
                    &native_remap,
                    &remap_slot,
                );
            }
        }

        let mut iterators = HashMap::new();
        for (idx, &keep) in self.live_iterators.iter().enumerate() {
            if keep {
                let (target, methods, _) = self.iterator_entries[idx];
                iterators.insert(
                    target.to_owned(),
                    BytecodeIteratorMethods {
                        into_iter: methods
                            .into_iter
                            .map(|f| func_remap[f].expect("reachable iterator into_iter")),
                        next: methods
                            .next
                            .map(|f| func_remap[f].expect("reachable iterator next")),
                    },
                );
            }
        }

        let mut trait_implementations = Vec::new();
        for (idx, &keep) in self.live_traits.iter().enumerate() {
            if keep {
                let imp = &self.module.trait_implementations[idx];
                let methods = imp
                    .methods
                    .iter()
                    .map(|(name, &f)| {
                        (
                            name.clone(),
                            func_remap[f].expect("reachable trait impl method"),
                        )
                    })
                    .collect();
                let generic_methods = imp
                    .generic_methods
                    .iter()
                    .map(|(name, f)| {
                        (
                            name.clone(),
                            func_remap[*f].expect("reachable generic trait impl method"),
                        )
                    })
                    .collect();
                trait_implementations.push(BytecodeTraitImplementation {
                    target: imp.target.clone(),
                    trait_name: imp.trait_name.clone(),
                    source: imp.source,
                    methods,
                    generic_methods,
                });
            }
        }

        let live_sources = collect_live_sources(
            &new_functions,
            &types,
            &imports,
            &native_imports,
            &trait_implementations,
        );
        let sources: Vec<SourceFile> = self
            .module
            .sources
            .iter()
            .filter(|source| live_sources.contains(&source.id))
            .cloned()
            .collect();

        let entry = func_remap[self.module.entry].expect("entry function is always live");

        let stats = PruneStats {
            functions_before: self.module.functions.len(),
            functions_after: new_functions.len(),
            types_before: self.module.types.len(),
            types_after: types.len(),
            data_slots_before: self.module.data.len(),
            data_slots_after: data.len(),
            imports_before: self.module.imports.len(),
            imports_after: imports.len(),
            native_imports_before: self.module.native_imports.len(),
            native_imports_after: native_imports.len(),
            trait_impls_before: self.module.trait_implementations.len(),
            trait_impls_after: trait_implementations.len(),
            iterators_before: self.module.iterators.len(),
            iterators_after: iterators.len(),
            sources_before: self.module.sources.len(),
            sources_after: sources.len(),
        };

        let pruned = BytecodeModule {
            data,
            instance_data: None,
            sources,
            functions: new_functions,
            types,
            imports,
            native_imports,
            native_targets: Rc::from([]),
            iterators,
            trait_implementations,
            entry,
            executable: self.module.executable,
        };

        (pruned, stats)
    }
}

fn compact_vec<T: Clone>(items: &[T], live: &[bool]) -> (Vec<T>, Vec<Option<usize>>) {
    let mut remap = vec![None; items.len()];
    let mut out = Vec::new();
    for (old_idx, &keep) in live.iter().enumerate() {
        if keep {
            remap[old_idx] = Some(out.len());
            out.push(items[old_idx].clone());
        }
    }
    (out, remap)
}

fn remap_instruction(
    instruction: &mut Instruction,
    func_remap: &[Option<usize>],
    type_remap: &[Option<usize>],
    import_remap: &[Option<usize>],
    native_remap: &[Option<usize>],
    remap_slot: &dyn Fn(usize) -> usize,
) {
    match instruction {
        Instruction::Call { function, .. }
        | Instruction::LoadFunction { function, .. }
        | Instruction::BindMethod { function, .. }
        | Instruction::CreateClosure { function, .. } => {
            *function = func_remap[*function].expect("reachable function");
        }
        Instruction::CallImport { import, .. } => {
            *import = import_remap[*import].expect("reachable import");
        }
        Instruction::CallNative { import, .. } => {
            *import = native_remap[*import].expect("reachable native import");
        }
        Instruction::Construct { type_id, .. }
        | Instruction::ReadTag { type_id, .. }
        | Instruction::ProjectField { type_id, .. } => {
            *type_id = type_remap[*type_id].expect("reachable type");
        }
        Instruction::TakePlace { place, .. }
        | Instruction::BorrowPlace { place, .. }
        | Instruction::StorePlace { place, .. } => {
            for projection in &mut place.projections {
                if let BytecodeProjection::RecordField { type_id, .. } = projection {
                    *type_id = type_remap[*type_id].expect("reachable record field type");
                }
            }
        }
        Instruction::BindModuleLocal { slot, .. } => {
            *slot = remap_slot(*slot);
        }
        Instruction::InitLocal {
            module_slot: Some(slot),
            ..
        } => {
            *slot = remap_slot(*slot);
        }
        _ => {}
    }
}

fn extract_target_type_ids(text: &str, type_name_to_id: &HashMap<&str, usize>) -> Vec<usize> {
    if let Some(&id) = type_name_to_id.get(text) {
        return vec![id];
    }
    let Ok(tokens) = rils_frontend::lexer::lex(&format!("type __PruneTarget = {text};")) else {
        return Vec::new();
    };
    let Ok(program) = rils_frontend::parser::parse_builtin_declarations(tokens) else {
        return Vec::new();
    };
    let [crate::ast::Stmt::TypeAlias { target, .. }] = program.statements.as_slice() else {
        return Vec::new();
    };
    let mut ids = Vec::new();
    collect_type_ids_from_type(target, type_name_to_id, &mut ids);
    ids.sort_unstable();
    ids.dedup();
    ids
}

fn collect_type_ids_from_type(
    ty: &Type,
    type_name_to_id: &HashMap<&str, usize>,
    out: &mut Vec<usize>,
) {
    match ty {
        Type::Named { name, arguments } => {
            if let Some(&id) = type_name_to_id.get(name.as_str()) {
                out.push(id);
            }
            for arg in arguments {
                collect_type_ids_from_type(arg, type_name_to_id, out);
            }
        }
        Type::Tuple(elements) => {
            for element in elements {
                collect_type_ids_from_type(element, type_name_to_id, out);
            }
        }
        Type::Reference { inner, .. }
        | Type::Array { element: inner, .. }
        | Type::ArrayParameter { element: inner, .. }
        | Type::Slice(inner)
        | Type::Option(inner) => collect_type_ids_from_type(inner, type_name_to_id, out),
        Type::Result(ok, err) => {
            collect_type_ids_from_type(ok, type_name_to_id, out);
            collect_type_ids_from_type(err, type_name_to_id, out);
        }
        Type::Function {
            parameters,
            return_type,
        } => {
            if let Some(params) = parameters {
                for param in params {
                    collect_type_ids_from_type(param, type_name_to_id, out);
                }
            }
            collect_type_ids_from_type(return_type, type_name_to_id, out);
        }
        Type::BoundVariable { bounds, .. } => {
            for bound in bounds {
                collect_type_ids_from_type(bound, type_name_to_id, out);
            }
        }
        Type::Associated {
            base,
            trait_arguments,
            arguments,
            ..
        } => {
            collect_type_ids_from_type(base, type_name_to_id, out);
            for arg in trait_arguments {
                collect_type_ids_from_type(arg, type_name_to_id, out);
            }
            for arg in arguments {
                collect_type_ids_from_type(arg, type_name_to_id, out);
            }
        }
        _ => {}
    }
}

fn collect_live_sources(
    functions: &[BytecodeFunction],
    types: &[RuntimeType],
    imports: &[BytecodeImport],
    native_imports: &[BytecodeNativeImport],
    trait_implementations: &[BytecodeTraitImplementation],
) -> HashSet<SourceId> {
    let mut sources = HashSet::new();
    let mut record = |id: SourceId| {
        if id != SourceId::UNKNOWN {
            sources.insert(id);
        }
    };

    for function in functions {
        record(function.span.source);
        for ty in &function.register_types {
            collect_type_sources(ty, &mut record);
        }
        for ty in &function.local_types {
            collect_type_sources(ty, &mut record);
        }
        for ty in &function.parameter_types {
            collect_type_sources(ty, &mut record);
        }
        collect_type_sources(&function.return_type, &mut record);
        for op in &function.instructions {
            record(op.span.source);
            match &op.instruction {
                Instruction::Construct { arguments, .. } => {
                    for arg in arguments {
                        collect_type_sources(arg, &mut record);
                    }
                }
                Instruction::BuildTuple { expected, .. }
                | Instruction::BuildArray { expected, .. }
                | Instruction::BuildRepeatArray { expected, .. } => {
                    collect_type_sources(expected, &mut record);
                }
                Instruction::BuildOptionNone { item_type, .. }
                | Instruction::BuildOptionSome { item_type, .. } => {
                    collect_type_sources(item_type, &mut record);
                }
                Instruction::BuildResultOk { result_type, .. }
                | Instruction::BuildResultErr { result_type, .. } => {
                    collect_type_sources(result_type, &mut record);
                }
                _ => {}
            }
        }
    }

    for runtime_type in types {
        match runtime_type {
            RuntimeType::Struct(def) => {
                for param in &def.generic_parameters {
                    record(param.span.source);
                    for bound in &param.bounds {
                        collect_type_sources(bound, &mut record);
                    }
                    if let Some(default) = &param.default {
                        collect_type_sources(default, &mut record);
                    }
                }
                for field in &def.fields {
                    record(field.span.source);
                    collect_type_sources(&field.type_annotation, &mut record);
                }
            }
            RuntimeType::Enum(def) => {
                for param in &def.generic_parameters {
                    record(param.span.source);
                    for bound in &param.bounds {
                        collect_type_sources(bound, &mut record);
                    }
                    if let Some(default) = &param.default {
                        collect_type_sources(default, &mut record);
                    }
                }
                for variant in &def.variants {
                    match variant {
                        crate::ast::EnumVariant::Unit { span, .. } => record(span.source),
                        crate::ast::EnumVariant::Tuple { fields, span, .. } => {
                            record(span.source);
                            for field in fields {
                                collect_type_sources(field, &mut record);
                            }
                        }
                        crate::ast::EnumVariant::Record { fields, span, .. } => {
                            record(span.source);
                            for field in fields {
                                record(field.span.source);
                                collect_type_sources(&field.type_annotation, &mut record);
                            }
                        }
                    }
                }
            }
        }
    }

    for import in imports {
        collect_signature_sources(&import.signature, &mut record);
    }
    for import in native_imports {
        collect_signature_sources(&import.signature, &mut record);
    }
    for imp in trait_implementations {
        record(imp.source);
    }

    sources
}

fn collect_signature_sources(signature: &FunctionSignature, record: &mut impl FnMut(SourceId)) {
    if let Some(params) = &signature.parameters {
        for param in params {
            collect_type_sources(param, record);
        }
    }
    collect_type_sources(&signature.return_type, record);
}

fn collect_type_sources(ty: &Type, record: &mut impl FnMut(SourceId)) {
    match ty {
        Type::IntegerVariable(span) | Type::FloatVariable(span) => record(span.source),
        Type::Tuple(elements) => {
            for element in elements {
                collect_type_sources(element, record);
            }
        }
        Type::Reference { inner, .. }
        | Type::Array { element: inner, .. }
        | Type::ArrayParameter { element: inner, .. }
        | Type::Slice(inner)
        | Type::Option(inner) => collect_type_sources(inner, record),
        Type::Result(ok, err) => {
            collect_type_sources(ok, record);
            collect_type_sources(err, record);
        }
        Type::Function {
            parameters,
            return_type,
        } => {
            if let Some(params) = parameters {
                for param in params {
                    collect_type_sources(param, record);
                }
            }
            collect_type_sources(return_type, record);
        }
        Type::Named { arguments, .. } => {
            for arg in arguments {
                collect_type_sources(arg, record);
            }
        }
        Type::BoundVariable { bounds, .. } => {
            for bound in bounds {
                collect_type_sources(bound, record);
            }
        }
        Type::Associated {
            base,
            trait_arguments,
            arguments,
            ..
        } => {
            collect_type_sources(base, record);
            for arg in trait_arguments {
                collect_type_sources(arg, record);
            }
            for arg in arguments {
                collect_type_sources(arg, record);
            }
        }
        _ => {}
    }
}
