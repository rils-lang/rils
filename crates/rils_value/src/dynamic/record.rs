//! Composed layouts for user-defined records with individually movable fields.

use std::{
    alloc::Layout,
    collections::HashMap,
    ptr,
    rc::{Rc, Weak},
};

use rils_syntax::Type;

use super::{DropKind, DynamicLayout, DynamicValue, LayoutNode};

/// Memoize a binding for each live immutable layout without retaining its domain.
pub struct LayoutBindings<T> {
    entries: Vec<(Weak<LayoutNode>, T)>,
}

impl<T> Default for LayoutBindings<T> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
        }
    }
}

impl<T> LayoutBindings<T> {
    pub fn get_or_insert_with(
        &mut self,
        layout: &DynamicLayout,
        bind: impl FnOnce() -> T,
    ) -> &mut T {
        if let Some(i) = self
            .entries
            .iter()
            .position(|(node, _)| node.as_ptr() == Rc::as_ptr(&layout.node))
        {
            return &mut self.entries[i].1;
        }
        self.entries.retain(|(node, _)| node.strong_count() != 0);
        self.entries.push((Rc::downgrade(&layout.node), bind()));
        &mut self.entries.last_mut().expect("inserted layout binding").1
    }
}

#[derive(Default)]
pub struct FieldLookup {
    name: String,
    layouts: LayoutBindings<Option<usize>>,
}

impl FieldLookup {
    pub fn index(&mut self, layout: &DynamicLayout, name: &str) -> Option<usize> {
        if self.name != name {
            // A persistent interpreter can reuse expression IDs in a later evaluation.
            name.clone_into(&mut self.name);
            self.layouts.entries.clear();
        }
        *self
            .layouts
            .get_or_insert_with(layout, || layout.record_field_index(name))
    }
}

/// A field's declaration-order position and aligned offset within a record.
pub struct DynamicField {
    name: String,
    pub(super) layout: Rc<DynamicLayout>,
    offset: usize,
}

impl Clone for DynamicField {
    fn clone(&self) -> Self {
        Self {
            name: self.name.clone(),
            layout: self.layout_handle(),
            offset: self.offset,
        }
    }
}

impl DynamicField {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn layout(&self) -> &DynamicLayout {
        &self.layout
    }

    pub fn layout_handle(&self) -> Rc<DynamicLayout> {
        self.layout.retained()
    }

    pub fn offset(&self) -> usize {
        self.offset
    }
}

#[derive(Clone)]
pub(super) struct RecordLayout {
    pub(super) fields: Vec<DynamicField>,
    indices: HashMap<String, usize>,
}

impl RecordLayout {
    pub(super) fn field(&self, index: usize) -> Result<&DynamicField, String> {
        self.fields
            .get(index)
            .ok_or_else(|| format!("record field index {index} is out of bounds"))
    }
}

impl DynamicLayout {
    /// Compose a concrete record layout after all generic arguments are known.
    /// Initialization state belongs to the owner, outside the field payload.
    pub fn record(rils_type: Type, fields: Vec<(String, Rc<Self>)>) -> Result<Rc<Self>, String> {
        if !matches!(rils_type, Type::Named { .. }) {
            return Err("record layout requires a named Rils type".into());
        }
        Self::aggregate(rils_type, fields)
    }

    /// Apply a declaration's explicit Copy capability to a physical record layout.
    pub fn record_with_copy(
        rils_type: Type,
        fields: Vec<(String, Rc<Self>)>,
        declared_copy: bool,
    ) -> Result<Rc<Self>, String> {
        let layout = Self::record(rils_type, fields)?;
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

    /// Compose a tuple or fixed array using the same movable, aligned slots as
    /// records. Each child keeps its own layout and destructor.
    pub fn aggregate(rils_type: Type, fields: Vec<(String, Rc<Self>)>) -> Result<Rc<Self>, String> {
        match &rils_type {
            Type::Named { .. } => {}
            Type::Tuple(elements) if elements.len() == fields.len() => {
                for (index, ((_, field), expected)) in fields.iter().zip(elements).enumerate() {
                    if field.rils_type() != expected {
                        return Err(format!("tuple element {index} has a different type"));
                    }
                }
            }
            Type::Array { element, length } if *length == fields.len() => {
                if fields
                    .iter()
                    .any(|(_, field)| field.rils_type() != element.as_ref())
                {
                    return Err("array element has a different type".into());
                }
            }
            _ => {
                return Err(
                    "aggregate layout requires matching record, tuple, or array fields".into(),
                );
            }
        }
        if let Type::Array { length, .. } = rils_type {
            let item = fields
                .first()
                .ok_or("empty array layout requires an explicit element descriptor")?
                .1
                .clone();
            return Self::array(item, length);
        }
        let mut layout = Layout::new::<()>();
        let mut copy = true;
        let mut bitwise_copy = true;
        let mut metadata = Vec::with_capacity(fields.len());
        let mut indices = HashMap::with_capacity(fields.len());
        for (name, field_layout) in fields {
            if indices.insert(name.clone(), metadata.len()).is_some() {
                return Err(format!("duplicate record field `{name}`"));
            }
            let (extended, offset) = layout
                .extend(field_layout.layout)
                .map_err(|_| format!("record field `{name}` exceeds the address space"))?;
            layout = extended;
            copy &= field_layout.copy;
            bitwise_copy &= field_layout.bitwise_copy;
            metadata.push(DynamicField {
                name,
                layout: field_layout,
                offset,
            });
        }
        Ok(Self::from_node(LayoutNode {
            rils_type,
            layout: layout.pad_to_align(),
            copy,
            bitwise_copy,
            drop_kind: DropKind::Record(Rc::new(RecordLayout {
                fields: metadata,
                indices,
            })),
        }))
    }

    pub fn record_fields(&self) -> Option<&[DynamicField]> {
        let DropKind::Record(record) = &self.drop_kind else {
            return None;
        };
        Some(&record.fields)
    }

    pub fn record_field_index(&self, name: &str) -> Option<usize> {
        if let DropKind::Array { length, .. } = &self.drop_kind {
            let index = name.parse::<usize>().ok()?;
            return (index < *length && index.to_string() == name).then_some(index);
        }
        let DropKind::Record(record) = &self.drop_kind else {
            return None;
        };
        record.indices.get(name).copied()
    }
}

impl DynamicValue {
    /// Move fields into declaration-order slots of a composed record.
    pub fn record(descriptor: Rc<DynamicLayout>, mut values: Vec<Self>) -> Result<Self, String> {
        let count = descriptor
            .field_count()
            .ok_or("record constructor requires an inline aggregate layout")?;
        if values.len() != count {
            return Err(format!(
                "record requires {count} fields, found {}",
                values.len()
            ));
        }
        for (index, value) in values.iter().enumerate() {
            value.ensure_initialized()?;
            if value.has_active_references()? {
                return Err("cannot transfer referenced record fields".into());
            }
            if !descriptor
                .field_layout(index)?
                .compatible_with(&value.descriptor)
            {
                return Err(format!(
                    "record field at index {index} has a different layout"
                ));
            }
        }
        let mut result = Self::uninitialized(descriptor.clone());
        let mut state = super::InitState::Full;
        for (index, value) in values.iter_mut().enumerate() {
            let (offset, _) = descriptor.field_slot(index).expect("validated field");
            // SAFETY: exact layouts were validated before any ownership moved.
            unsafe {
                ptr::copy_nonoverlapping(
                    value.storage.pointer(),
                    result.storage.pointer_mut().add(offset),
                    value.storage.size(),
                );
            }
            state.replace(
                &[super::DynamicPathStep::Field(index)],
                std::mem::take(&mut value.state),
            );
        }
        result.state = state;
        Ok(result)
    }

    pub fn field_is_live(&self, index: usize) -> Result<bool, String> {
        self.path_field_is_live(&[super::DynamicPathStep::Field(index)])
    }
    pub fn with_field_path<T: 'static, R>(
        &self,
        path: &[usize],
        f: impl FnOnce(&T) -> R,
    ) -> Result<R, String> {
        self.with_path(&field_path(path)?, f)
    }
    pub fn with_field_path_mut<T: 'static, R>(
        &mut self,
        path: &[usize],
        f: impl FnOnce(&mut T) -> R,
    ) -> Result<R, String> {
        self.with_path_mut(&field_path(path)?, f)
    }
    pub fn take_field_path(&mut self, path: &[usize]) -> Result<Self, String> {
        self.take_path_field(&field_path(path)?)
    }
    pub fn put_field_path(&mut self, path: &[usize], value: Self) -> Result<(), String> {
        self.put_path_field(&field_path(path)?, value)
    }
    pub fn with_field<T: 'static, R>(
        &self,
        index: usize,
        f: impl FnOnce(&T) -> R,
    ) -> Result<R, String> {
        self.with_path(&[super::DynamicPathStep::Field(index)], f)
    }
    pub fn with_field_mut<T: 'static, R>(
        &mut self,
        index: usize,
        f: impl FnOnce(&mut T) -> R,
    ) -> Result<R, String> {
        self.with_path_mut(&[super::DynamicPathStep::Field(index)], f)
    }
    pub fn take_field(&mut self, index: usize) -> Result<Self, String> {
        self.take_path_field(&[super::DynamicPathStep::Field(index)])
    }
    pub fn put_field(&mut self, index: usize, value: Self) -> Result<(), String> {
        self.put_path_field(&[super::DynamicPathStep::Field(index)], value)
    }
}

fn field_path(path: &[usize]) -> Result<Vec<super::DynamicPathStep>, String> {
    if path.is_empty() {
        return Err("record field path is empty".into());
    }
    Ok(path
        .iter()
        .copied()
        .map(super::DynamicPathStep::Field)
        .collect())
}
