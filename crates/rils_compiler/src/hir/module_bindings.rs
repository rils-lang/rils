//! Only module declarations referenced from another frame need execution-wide storage.
use super::*;
use rils_frontend::DefId;

pub(super) struct ModuleBindings {
    pub(super) data: Vec<rils_frontend::constant_data::DataSlot>,
    declarations: HashMap<DefId, bool>,
    pub(super) slots: HashMap<DefId, usize>,
}

impl ModuleBindings {
    pub(super) fn new(
        resolver: &rils_frontend::semantic::DeclarationTypeResolver,
        definitions: &rils_frontend::semantic::DefMap,
    ) -> Self {
        let mut declarations: HashMap<_, _> = resolver
            .module_let_declarations()
            .filter_map(|(span, mutable)| Some((definitions.resolution(span)?, mutable)))
            .collect();
        let mut data = Vec::new();
        let mut slots = HashMap::new();
        for (_, item) in resolver.data_items() {
            let (Some(id), Ok(value)) = (definitions.resolution(item.span), &item.value) else {
                continue;
            };
            slots.insert(id, data.len());
            declarations.insert(id, item.mutable);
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
        let mutable = *bindings.declarations.get(&id)?;
        let next = bindings.slots.len();
        let slot = *bindings.slots.entry(id).or_insert(next);
        Some(*self.module_locals.entry(slot).or_insert_with(|| {
            let local = self.mutable.len();
            self.mutable.push(mutable);
            // A lexical block must not clear the module's shared storage on exit.
            self.captured.insert(local);
            local
        }))
    }
}
