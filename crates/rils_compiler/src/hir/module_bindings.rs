//! Only module declarations referenced from another frame need execution-wide storage.
use super::*;
use rils_frontend::DefId;

pub(super) struct ModuleBindings {
    pub(super) data: Vec<rils_frontend::constant_data::DataSlot>,
    declarations: HashMap<DefId, (bool, Type)>,
    pub(super) slots: HashMap<DefId, usize>,
    def_keys: HashMap<DefId, String>,
    key_to_def: HashMap<String, DefId>,
}

impl ModuleBindings {
    pub(super) fn new(
        resolver: &rils_frontend::semantic::DeclarationTypeResolver,
        definitions: &rils_frontend::semantic::DefMap,
        sources: &[SourceFile],
    ) -> Self {
        let source_names: HashMap<SourceId, &str> =
            sources.iter().map(|s| (s.id, s.name.as_str())).collect();
        let mut def_keys = HashMap::new();
        let mut key_to_def = HashMap::new();
        let mut declarations: HashMap<_, _> = resolver
            .module_let_declarations()
            .filter_map(|(span, mutable)| {
                let id = definitions.resolution(span)?;
                let ty = definitions
                    .definition(id)
                    .and_then(|def| def.inferred_type.clone())
                    .map(|ty| resolver.resolve_canonical(&ty))
                    .unwrap_or(Type::Unit);
                let src = source_names.get(&span.source).copied().unwrap_or("");
                let key = format!("let:{src}:{}:{}", span.start, span.end);
                def_keys.insert(id, key.clone());
                key_to_def.insert(key, id);
                Some((id, (mutable, ty)))
            })
            .collect();
        let mut data = Vec::new();
        let mut slots = HashMap::new();
        for (path, item) in resolver.data_items() {
            let (Some(id), Ok(value)) = (definitions.resolution(item.span), &item.value) else {
                continue;
            };
            let key = format!("data:{path}");
            def_keys.insert(id, key.clone());
            key_to_def.insert(key, id);
            slots.insert(id, data.len());
            declarations.insert(id, (item.mutable, item.ty.clone()));
            data.push(rils_frontend::constant_data::DataSlot {
                mutable: item.mutable,
                constant: matches!(item.kind, crate::ast::BindingKind::Const(_)),
                ty: item.ty.clone(),
                value: value.clone(),
            });
        }
        Self {
            data,
            declarations,
            slots,
            def_keys,
            key_to_def,
        }
    }

    pub(super) fn slot_info(&self, slot: usize) -> Option<(String, u128)> {
        let def_id = self
            .slots
            .iter()
            .find_map(|(id, &s)| (s == slot).then_some(*id))?;
        let key = self.def_keys.get(&def_id)?.clone();
        let hash = self.hash_slot_declaration(def_id, slot)?;
        Some((key, hash))
    }

    pub(super) fn ensure_slot_for_key(&mut self, key: &str) -> Option<(usize, u128)> {
        let def_id = *self.key_to_def.get(key)?;
        if !self.declarations.contains_key(&def_id) {
            return None;
        }
        let next = self.slots.len();
        let slot = *self.slots.entry(def_id).or_insert(next);
        let hash = self.hash_slot_declaration(def_id, slot)?;
        Some((slot, hash))
    }

    fn hash_slot_declaration(&self, def_id: DefId, slot: usize) -> Option<u128> {
        let (mutable, ty) = self.declarations.get(&def_id)?;
        let mut h = crate::incremental::Fingerprint128::new();
        h.write_u8(u8::from(*mutable));
        h.write_str(&format!("{ty:?}"));
        if let Some(data_slot) = self.data.get(slot) {
            h.write_u8(1);
            h.write_str(&format!("{data_slot:?}"));
        } else {
            h.write_u8(0);
        }
        Some(h.finish())
    }

    pub(super) fn update_let_type(&mut self, id: DefId, ty: Type) {
        if let Some((_, existing)) = self.declarations.get_mut(&id)
            && ty.is_concrete_type()
        {
            *existing = ty;
        }
    }
}

impl FunctionLowerer<'_> {
    pub(super) fn data_path_local(&self, segments: &[String], span: Span) -> bool {
        let Some(name) = segments.last() else {
            return false;
        };
        let member = Span::in_source(span.source, span.end.saturating_sub(name.len()), span.end);
        self.def_map.resolution(member).is_some_and(|id| {
            self.generated
                .module_bindings
                .borrow()
                .declarations
                .contains_key(&id)
        })
    }

    pub(super) fn value_local(&mut self, name: &str, span: Span) -> Option<LocalId> {
        if let Some(local) = self.lookup(name) {
            return Some(local);
        }
        self.module_local(span)
    }

    pub(super) fn module_local(&mut self, span: Span) -> Option<LocalId> {
        let id = self.def_map.resolution(span)?;
        let mut bindings = self.generated.module_bindings.borrow_mut();
        let (mutable, ty) = bindings.declarations.get(&id)?.clone();
        let next = bindings.slots.len();
        let slot = *bindings.slots.entry(id).or_insert(next);
        Some(*self.module_locals.entry(slot).or_insert_with(|| {
            let local = self.mutable.len();
            self.mutable.push(mutable);
            self.local_types.push(ty);
            local
        }))
    }
}
