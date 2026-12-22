//! Validated collection storage and declaration-derived entry projections.
use rils_syntax::Type;
use rils_value::{DynamicLayout, DynamicPathStep, DynamicValue, DynamicValueMut, DynamicValueRef};
use std::rc::Rc;

mod sequence;

/// The language type parameters that occupy one stored entry.
#[derive(Clone, Copy, Debug)]
pub enum EntryShape {
    Parameter(usize),
    Tuple(&'static [EntryShape]),
}

/// Generated from a collection's storage declaration, independently of its name.
#[derive(Clone, Copy, Debug)]
pub struct EntrySchema {
    pub target: Option<super::StructuralSequence>,
    pub owner: &'static str,
    pub parameters: usize,
    pub entry: EntryShape,
}

impl EntrySchema {
    pub fn validate(&self, layout: &DynamicLayout) -> Result<(), String> {
        if let Some(target) = self.target {
            if self.parameters != 1 || !matches!(self.entry, EntryShape::Parameter(0)) {
                return Err("structural sequence requires its declared element schema".into());
            }
            let item = layout
                .indexed_item_type()
                .ok_or("receiver requires indexed storage")?;
            match target {
                super::StructuralSequence::Array { .. }
                    if target.argument(layout.rils_type()) != Some(item)
                        || !matches!(layout.rils_type(), Type::Array { length, .. } if layout.field_count() == Some(*length)) =>
                {
                    return Err(format!("wrong {} receiver", self.owner));
                }
                _ => return Ok(()),
            }
        }
        let Type::Named { name, arguments } = layout.rils_type() else {
            return Err(format!("wrong {} receiver", self.owner));
        };
        if name != self.owner || arguments.len() != self.parameters {
            return Err(format!("wrong {} receiver", self.owner));
        }
        let entry = layout
            .sequence_item_type()
            .ok_or("collection requires sequence storage")?;
        let mut seen = vec![false; self.parameters];
        self.entry.validate(entry, arguments, &mut seen)?;
        if seen.iter().any(|seen| !seen) {
            return Err("entry schema omits a language type parameter".into());
        }
        Ok(())
    }

    /// Resolve the language receiver without changing its physical storage.
    pub fn receiver(&self, layout: &DynamicLayout) -> Result<(Type, Vec<Type>), String> {
        self.validate(layout)?;
        if let Some(target) = self.target {
            let item = layout
                .indexed_item_type()
                .ok_or("receiver requires indexed storage")?
                .clone();
            let receiver = match target {
                super::StructuralSequence::Slice { .. } => Type::Slice(Box::new(item.clone())),
                _ => layout.rils_type().clone(),
            };
            return Ok((receiver, vec![item]));
        }
        let Type::Named { arguments, .. } = layout.rils_type() else {
            unreachable!()
        };
        Ok((layout.rils_type().clone(), arguments.clone()))
    }

    pub fn parameter_path(&self, parameter: usize) -> Result<Vec<DynamicPathStep>, String> {
        let mut path = Vec::new();
        if parameter < self.parameters && self.entry.find(parameter, &mut path) {
            Ok(path)
        } else {
            Err(format!("entry schema has no parameter {parameter}"))
        }
    }

    pub fn parameter_layout(
        &self,
        layout: &DynamicLayout,
        parameter: usize,
    ) -> Result<Rc<DynamicLayout>, String> {
        self.validate(layout)?;
        let mut current = layout.indexed_item()?;
        for step in self.parameter_path(parameter)? {
            let DynamicPathStep::Field(index) = step else {
                unreachable!()
            };
            current = current
                .record_fields()
                .and_then(|fields| fields.get(index))
                .ok_or("entry schema requires a tuple field")?
                .layout_handle();
        }
        Ok(current)
    }

    pub fn project<'a>(
        &self,
        mut entry: DynamicValueRef<'a>,
        parameter: usize,
    ) -> Result<DynamicValueRef<'a>, String> {
        for step in self.parameter_path(parameter)? {
            entry = entry.project(step)?;
        }
        Ok(entry)
    }

    pub fn take(&self, mut entry: DynamicValue, parameter: usize) -> Result<DynamicValue, String> {
        let path = self.parameter_path(parameter)?;
        if path.is_empty() {
            Ok(entry)
        } else {
            entry.take_path_field(&path)
        }
    }

    /// Move language arguments into the declared entry shape, including reordered tuples.
    pub fn build_entry(
        &self,
        layout: Rc<DynamicLayout>,
        parameters: Vec<DynamicValue>,
    ) -> Result<DynamicValue, String> {
        if parameters.len() != self.parameters {
            return Err("entry argument count does not match its declaration".into());
        }
        let mut parameters: Vec<_> = parameters.into_iter().map(Some).collect();
        let result = self.entry.build(layout, &mut parameters)?;
        if parameters.iter().any(Option::is_some) {
            return Err("entry schema omits a language type parameter".into());
        }
        Ok(result)
    }
}

impl EntryShape {
    fn validate(&self, ty: &Type, types: &[Type], seen: &mut [bool]) -> Result<(), String> {
        match self {
            Self::Parameter(index) => {
                let expected = types
                    .get(*index)
                    .ok_or("entry parameter index is out of bounds")?;
                if std::mem::replace(&mut seen[*index], true) {
                    return Err("entry schema repeats a language type parameter".into());
                }
                if ty != expected {
                    return Err("entry parameter layout does not match its declaration".into());
                }
            }
            Self::Tuple(shapes) => {
                let Type::Tuple(fields) = ty else {
                    return Err("entry schema requires a tuple layout".into());
                };
                if fields.len() != shapes.len() {
                    return Err("entry tuple arity does not match its declaration".into());
                }
                for (shape, field) in shapes.iter().zip(fields) {
                    shape.validate(field, types, seen)?;
                }
            }
        }
        Ok(())
    }

    fn find(&self, parameter: usize, path: &mut Vec<DynamicPathStep>) -> bool {
        match self {
            Self::Parameter(index) => *index == parameter,
            Self::Tuple(shapes) => {
                for (index, shape) in shapes.iter().enumerate() {
                    path.push(DynamicPathStep::Field(index));
                    if shape.find(parameter, path) {
                        return true;
                    }
                    path.pop();
                }
                false
            }
        }
    }

    fn build(
        &self,
        layout: Rc<DynamicLayout>,
        parameters: &mut [Option<DynamicValue>],
    ) -> Result<DynamicValue, String> {
        match self {
            Self::Parameter(index) => {
                let value = parameters
                    .get_mut(*index)
                    .and_then(Option::take)
                    .ok_or("entry parameter is absent or repeated")?;
                if !layout.compatible_with(value.descriptor()) {
                    return Err("entry argument has a different native layout".into());
                }
                Ok(value)
            }
            Self::Tuple(shapes) => {
                let fields = layout.record_fields().ok_or("entry tuple has no fields")?;
                if fields.len() != shapes.len() {
                    return Err("entry tuple arity does not match its declaration".into());
                }
                let values = shapes
                    .iter()
                    .zip(fields)
                    .map(|(shape, field)| shape.build(field.layout_handle(), parameters))
                    .collect::<Result<Vec<_>, _>>()?;
                DynamicValue::record(layout, values)
            }
        }
    }
}

/// Execution supplies cloning without defining collection policy.
pub trait NativeServices {
    fn clone_value(&self, value: DynamicValueRef<'_>) -> Result<DynamicValue, String>;
}

pub struct SharedAccess<'a> {
    pub(crate) view: DynamicValueRef<'a>,
    pub(crate) schema: &'a EntrySchema,
    pub(crate) services: &'a dyn NativeServices,
    pub(crate) window: Option<(usize, usize)>,
}
impl<'a> SharedAccess<'a> {
    pub fn new(
        view: DynamicValueRef<'a>,
        schema: &'a EntrySchema,
        services: &'a dyn NativeServices,
    ) -> Result<Self, String> {
        schema.validate(view.layout()?.as_ref())?;
        view.indexed()?;
        Ok(Self {
            view,
            schema,
            services,
            window: None,
        })
    }

    pub fn with_window(mut self, window: Option<(usize, usize)>) -> Self {
        self.window = window;
        self
    }
}

type InsertObserver<'a> = dyn Fn(DynamicValueRef<'_>) -> Result<(), String> + 'a;

pub struct MutableAccess<'a, B: super::SequenceStorage = super::Contiguous> {
    backend: std::marker::PhantomData<B>,
    pub(crate) view: DynamicValueMut<'a>,
    after_insert: Option<&'a InsertObserver<'a>>,
}
impl<'a, B: super::SequenceStorage> MutableAccess<'a, B> {
    pub fn new(view: DynamicValueMut<'a>, schema: &EntrySchema) -> Result<Self, String> {
        schema.validate(view.view().layout()?.as_ref())?;
        view.sequence_len()?;
        Ok(Self {
            view,
            backend: std::marker::PhantomData,
            after_insert: None,
        })
    }
    /// Observe only installed values, including a successful prefix of a fallible extend.
    pub fn after_insert(
        mut self,
        observe: &'a dyn Fn(DynamicValueRef<'_>) -> Result<(), String>,
    ) -> Self {
        self.after_insert = Some(observe);
        self
    }
    pub(crate) fn with_backend<R>(
        &mut self,
        callback: impl FnOnce(&mut B) -> Result<R, String>,
    ) -> Result<R, String> {
        self.view.with_sequence_backend(callback)
    }
}

impl super::SequenceRead for SharedAccess<'_> {
    fn len(&self) -> usize {
        if let Some((start, end)) = self.window {
            return end - start;
        }
        self.view
            .indexed()
            .expect("validated indexed storage")
            .len()
    }
}
impl<B: super::SequenceStorage> super::SequenceRead for MutableAccess<'_, B> {
    fn len(&self) -> usize {
        self.view
            .sequence_len()
            .expect("validated sequence storage")
    }
}
impl<B: super::SequenceStorage> super::SequenceClear for MutableAccess<'_, B> {
    type ClearOutput = Result<(), String>;
    fn clear(&mut self) -> Self::ClearOutput {
        self.with_backend(|storage| storage.truncate(0))
    }
}
