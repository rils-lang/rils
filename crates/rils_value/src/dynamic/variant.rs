//! Tagged native layouts for result and user enum payloads.

use std::{alloc::Layout, any::TypeId, ptr, rc::Rc};

use rils_syntax::Type;

use super::{DropKind, DynamicLayout, DynamicValue, LayoutNode};

#[derive(Clone)]
pub(super) struct VariantLayout {
    pub(super) alternatives: Vec<Rc<DynamicLayout>>,
    pub(super) names: Option<Vec<String>>,
    pub(super) payload_offset: usize,
}

impl DynamicLayout {
    /// Build a tagged union of concrete child layouts. The tag is a u32 and
    /// the payload starts at the maximum required alignment of all children.
    pub fn variant(ty: Type, alternatives: Vec<Rc<Self>>) -> Result<Rc<Self>, String> {
        Self::variant_with_names(ty, alternatives, None)
    }

    /// Keep source variant names alongside a user enum's payload layouts.
    pub fn named_variant(
        ty: Type,
        alternatives: Vec<(String, Rc<Self>)>,
    ) -> Result<Rc<Self>, String> {
        let (names, layouts): (Vec<_>, Vec<_>) = alternatives.into_iter().unzip();
        Self::variant_with_names(ty, layouts, Some(names))
    }

    /// Only a validated explicit declaration can make a user enum Copy.
    pub fn named_variant_with_copy(
        ty: Type,
        alternatives: Vec<(String, Rc<Self>)>,
        declared_copy: bool,
    ) -> Result<Rc<Self>, String> {
        let layout = Self::named_variant(ty, alternatives)?;
        let mut node = (*layout.node).clone();
        let descriptor = &mut node;
        if declared_copy && !descriptor.copy {
            return Err(format!(
                "`{}` cannot implement Copy because it contains non-Copy fields",
                descriptor.rils_type
            ));
        }
        descriptor.copy &= declared_copy;
        descriptor.bitwise_copy &= declared_copy;
        Ok(Self::from_node(node))
    }

    fn variant_with_names(
        ty: Type,
        alternatives: Vec<Rc<Self>>,
        names: Option<Vec<String>>,
    ) -> Result<Rc<Self>, String> {
        if alternatives.is_empty() || alternatives.len() > u32::MAX as usize {
            return Err("variant layout requires between 1 and u32::MAX alternatives".into());
        }
        if matches!(ty, Type::Result(_, _)) && names.is_some() {
            return Err("result variant names are fixed by the language".into());
        }
        if let Type::Result(ok, error) = &ty {
            if alternatives.len() != 2
                || alternatives[0].rils_type() != ok.as_ref()
                || alternatives[1].rils_type() != error.as_ref()
            {
                return Err("result variant alternatives do not match their types".into());
            }
        } else if !matches!(ty, Type::Named { .. }) {
            return Err("variant layout requires a result or named enum type".into());
        }
        let payload_size = alternatives
            .iter()
            .map(|child| child.layout.size())
            .max()
            .expect("nonempty alternatives");
        let payload_align = alternatives
            .iter()
            .map(|child| child.layout.align())
            .max()
            .expect("nonempty alternatives");
        let payload = Layout::from_size_align(payload_size, payload_align)
            .map_err(|_| "variant payload exceeds the address space".to_owned())?;
        let (layout, payload_offset) = Layout::new::<u32>()
            .extend(payload)
            .map_err(|_| "variant layout exceeds the address space".to_owned())?;
        let copy = alternatives.iter().all(|child| child.copy);
        let bitwise_copy = alternatives.iter().all(|child| child.bitwise_copy);
        Ok(Self::from_node(LayoutNode {
            rils_type: ty,
            layout: layout.pad_to_align(),
            copy,
            bitwise_copy,
            drop_kind: DropKind::Variant(Rc::new(VariantLayout {
                alternatives,
                names,
                payload_offset,
            })),
        }))
    }

    pub fn variant_name(&self, index: usize) -> Option<&str> {
        match &self.drop_kind {
            DropKind::Variant(variant) => variant
                .names
                .as_ref()
                .and_then(|names| names.get(index))
                .map(String::as_str),
            _ => None,
        }
    }

    /// Inspect the layout kind without allocating owned child handles.
    pub fn is_variant(&self) -> bool {
        matches!(self.drop_kind, DropKind::Variant(_))
    }

    pub fn variant_alternatives(&self) -> Option<Vec<Rc<Self>>> {
        match &self.drop_kind {
            DropKind::Variant(variant) => Some(
                variant
                    .alternatives
                    .iter()
                    .map(|child| child.retained())
                    .collect(),
            ),
            _ => None,
        }
    }

    /// Constructor payload for a tagged layout, including the compact optional layout.
    pub fn variant_payload_layout(&self, index: usize) -> Option<Rc<Self>> {
        match &self.drop_kind {
            DropKind::Variant(variant) => variant
                .alternatives
                .get(index)
                .map(|child| child.retained()),
            DropKind::Option { item, .. } => match index {
                0 => Some(Self::copy_of::<()>(Type::Unit)),
                1 => Some(item.retained()),
                _ => None,
            },
            _ => None,
        }
    }
}

impl DynamicValue {
    /// Move a payload into one alternative of a tagged native layout.
    pub fn variant(
        descriptor: Rc<DynamicLayout>,
        index: usize,
        mut payload: Self,
    ) -> Result<Self, String> {
        payload.ensure_initialized()?;
        if payload.has_active_references()? {
            return Err("cannot transfer a referenced variant payload".into());
        }
        if matches!(descriptor.drop_kind, DropKind::Option { .. }) {
            return match index {
                0 if payload.descriptor.is_rust_type::<()>()
                    && payload.descriptor.rils_type() == &Type::Unit =>
                {
                    Self::none(descriptor)
                }
                1 => Self::some(descriptor, payload),
                _ => Err("invalid optional variant index or payload".into()),
            };
        }
        let DropKind::Variant(variant) = &descriptor.drop_kind else {
            return Err("variant constructor requires a variant layout".into());
        };
        let expected = variant
            .alternatives
            .get(index)
            .ok_or_else(|| format!("variant index {index} is out of bounds"))?;
        if !expected.compatible_with(&payload.descriptor) {
            return Err("variant payload has a different layout".into());
        }
        let mut result = Self::uninitialized(descriptor.clone());
        // SAFETY: the checked descriptor owns enough aligned payload space.
        // Clearing the source's live bit transfers its sole destructor.
        unsafe {
            ptr::copy_nonoverlapping(
                payload.storage.pointer(),
                result.storage.pointer_mut().add(variant.payload_offset),
                payload.storage.size(),
            );
            ptr::write(result.storage.pointer_mut().cast::<u32>(), index as u32);
        }
        result.state = super::InitState::Full;
        result.state.replace(
            &[super::DynamicPathStep::Variant(index)],
            std::mem::take(&mut payload.state),
        );
        Ok(result)
    }

    pub fn variant_index(&self) -> Result<usize, String> {
        self.ensure_initialized()?;
        if !matches!(self.descriptor.drop_kind, DropKind::Variant(_)) {
            return Err("value is not a variant".into());
        }
        // SAFETY: every initialized variant has a valid u32 tag.
        Ok(unsafe { ptr::read(self.storage.pointer().cast::<u32>()) as usize })
    }

    /// Copy the active payload when its concrete child layout is Copy.
    pub fn copy_variant_payload(&self) -> Result<Self, String> {
        let DropKind::Variant(variant) = &self.descriptor.drop_kind else {
            return Err("value is not a variant".into());
        };
        let index = self.variant_index()?;
        let child = &variant.alternatives[index];
        if !child.copy {
            return Err(format!("variant payload {} is not Copy", child.rils_type));
        }
        self.copy_path(&[super::DynamicPathStep::Variant(index)])
    }

    /// Borrow the active variant when its payload is a registered Rust leaf.
    pub fn with_variant<T: 'static, R>(
        &self,
        index: usize,
        f: impl FnOnce(&T) -> R,
    ) -> Result<R, String> {
        let DropKind::Variant(variant) = &self.descriptor.drop_kind else {
            return Err("value is not a variant".into());
        };
        if self.variant_index()? != index {
            return Err(format!("variant {index} is not active"));
        }
        let child = &variant.alternatives[index];
        if !matches!(child.drop_kind, DropKind::Rust { type_id, .. } if type_id == TypeId::of::<T>())
        {
            return Err(format!(
                "variant payload is not {}",
                std::any::type_name::<T>()
            ));
        }
        // SAFETY: the active tag selects an initialized T at the aligned offset.
        Ok(f(unsafe {
            &*self
                .storage
                .pointer()
                .add(variant.payload_offset)
                .cast::<T>()
        }))
    }

    /// Mutably borrow the active Rust payload through an exclusive parent.
    pub fn with_variant_mut<T: 'static, R>(
        &mut self,
        index: usize,
        f: impl FnOnce(&mut T) -> R,
    ) -> Result<R, String> {
        let DropKind::Variant(variant) = &self.descriptor.drop_kind else {
            return Err("value is not a variant".into());
        };
        if self.variant_index()? != index {
            return Err(format!("variant {index} is not active"));
        }
        let child = &variant.alternatives[index];
        if !matches!(child.drop_kind, DropKind::Rust { type_id, .. } if type_id == TypeId::of::<T>())
        {
            return Err(format!(
                "variant payload is not {}",
                std::any::type_name::<T>()
            ));
        }
        // SAFETY: the active tag selects T and &mut self covers the callback.
        Ok(f(unsafe {
            &mut *self
                .storage
                .pointer_mut()
                .add(variant.payload_offset)
                .cast::<T>()
        }))
    }

    /// Consume the variant and transfer ownership of its active payload.
    pub fn take_variant(mut self) -> Result<(usize, Self), String> {
        let DropKind::Variant(variant) = &self.descriptor.drop_kind else {
            return Err("value is not a variant".into());
        };
        let index = self.variant_index()?;
        let child = &variant.alternatives[index];
        let mut payload = Self::uninitialized(child.clone());
        // SAFETY: the tag selects the initialized child at the aligned offset.
        unsafe {
            ptr::copy_nonoverlapping(
                self.storage.pointer().add(variant.payload_offset),
                payload.storage.pointer_mut(),
                child.layout.size(),
            );
        }
        payload.state = self
            .state
            .take_child(super::DynamicPathStep::Variant(index));
        self.state = super::InitState::Empty;
        Ok((index, payload))
    }
}
