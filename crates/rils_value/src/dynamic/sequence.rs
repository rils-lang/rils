//! Sequence representations are selected by their registering declaration.
use super::{
    DeferredLayout, DropKind, DynamicLayout, DynamicValue, InitState, LayoutNode, SequenceBackend,
    SequenceBorrowLedger, sequence_backend::SequenceOps,
};
use rils_syntax::Type;
use std::rc::Rc;

impl DynamicLayout {
    /// Register a variable-length owned sequence using the selected backend's
    /// header, element projections, destruction and reference ledger.
    /// The caller chooses the Rils collection type through its declaration.
    pub fn sequence<B: SequenceBackend>(ty: Type, item: Rc<Self>) -> Rc<Self> {
        Self::from_node(LayoutNode {
            rils_type: ty,
            layout: SequenceOps::of::<B>().layout,
            copy: false,
            bitwise_copy: false,
            drop_kind: DropKind::Sequence {
                item: item.link(),
                backend: SequenceOps::of::<B>(),
            },
        })
    }

    pub fn sequence_deferred<B: SequenceBackend>(ty: Type, item: DeferredLayout) -> Rc<Self> {
        Self::from_node(LayoutNode {
            rils_type: ty,
            layout: SequenceOps::of::<B>().layout,
            copy: false,
            bitwise_copy: false,
            drop_kind: DropKind::Sequence {
                item: item.link.clone(),
                backend: SequenceOps::of::<B>(),
            },
        })
    }

    pub fn is_sequence(&self) -> bool {
        matches!(self.drop_kind, DropKind::Sequence { .. })
    }

    pub fn sequence_item_type(&self) -> Option<&Type> {
        match &self.drop_kind {
            DropKind::Sequence { item, .. } => Some(item.rils_type()),
            _ => None,
        }
    }

    pub fn sequence_item(&self) -> Result<Rc<Self>, String> {
        match &self.drop_kind {
            DropKind::Sequence { item, .. } => item.resolve(),
            _ => Err("value is not a sequence".into()),
        }
    }
}

impl DynamicValue {
    pub fn sequence(descriptor: Rc<DynamicLayout>, items: Vec<Self>) -> Result<Self, String> {
        Self::sequence_from_elements(descriptor, items.into_iter().map(Ok))
    }

    pub fn sequence_from_elements(
        descriptor: Rc<DynamicLayout>,
        values: impl Iterator<Item = Result<Self, String>>,
    ) -> Result<Self, String> {
        let DropKind::Sequence { backend, .. } = &descriptor.drop_kind else {
            return Err("sequence constructor requires a sequence layout".into());
        };
        let backend = *backend;
        let mut values = values.map(|value| {
            let value = value?;
            value.ensure_initialized()?;
            if !descriptor
                .sequence_item()?
                .compatible_with(&value.descriptor)
            {
                return Err("sequence item has a different layout".into());
            }
            if value.has_active_references()? {
                return Err("cannot transfer referenced sequence elements".into());
            }
            Ok(value)
        });
        let mut result = Self::uninitialized(descriptor.clone());
        // SAFETY: the declaration binds this allocation to exactly the registered header.
        unsafe { backend.build(result.storage.pointer_mut(), &descriptor, &mut values) }?;
        result.state = InitState::Full;
        Ok(result)
    }

    pub fn sequence_borrows(&self) -> Result<Rc<SequenceBorrowLedger>, String> {
        self.view().sequence_borrows()
    }
    pub fn sequence_len(&self) -> Result<usize, String> {
        self.view().sequence_len()
    }
    pub fn with_sequence_item<R>(
        &self,
        index: usize,
        f: impl FnOnce(super::DynamicValueRef<'_>) -> R,
    ) -> Result<R, String> {
        self.view().with_sequence_item(index, f)
    }
    pub fn replace_sequence_item(
        &mut self,
        index: usize,
        item: Self,
    ) -> Result<DynamicValue, String> {
        self.view_mut().replace_sequence_item(index, item)
    }
    pub fn drain_sequence(&mut self) -> Result<super::OwnedElements, String> {
        self.view_mut().drain_sequence()
    }
}
