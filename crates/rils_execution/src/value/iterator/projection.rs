//! Prepare reference and tuple projections once from a collection declaration.
use std::rc::Rc;

use rils_value::{DynamicLayout, DynamicPathStep, DynamicValue};

use crate::{Type, value::ReferenceValue};

use super::NativeRecordCodec;

/// The declaration determines which stored type parameter each reference projects.
pub(crate) enum BorrowedIteratorProjection {
    Reference { path: Vec<usize>, inner: Type },
    Tuple(Vec<Self>),
}

impl BorrowedIteratorProjection {
    pub(crate) fn item_type(&self) -> Type {
        match self {
            Self::Reference { inner, .. } => Type::Reference {
                mutable: false,
                inner: Box::new(inner.clone()),
            },
            Self::Tuple(fields) => Type::Tuple(fields.iter().map(Self::item_type).collect()),
        }
    }

    pub(super) fn prepare(self, codec: &NativeRecordCodec) -> Result<PreparedProjection, String> {
        let layout = codec.resolve_layout(&self.item_type(), &[])?;
        let kind = match self {
            Self::Reference { path, .. } => {
                Projection::Reference(path.into_iter().map(DynamicPathStep::Field).collect())
            }
            Self::Tuple(fields) => Projection::Tuple(
                fields
                    .into_iter()
                    .map(|field| field.prepare(codec))
                    .collect::<Result<_, _>>()?,
            ),
        };
        Ok(PreparedProjection { layout, kind })
    }
}

pub(super) struct PreparedProjection {
    pub(super) layout: Rc<DynamicLayout>,
    kind: Projection,
}

enum Projection {
    Reference(Vec<DynamicPathStep>),
    Tuple(Vec<PreparedProjection>),
}

impl PreparedProjection {
    pub(super) fn project(&self, entry: &Rc<ReferenceValue>) -> Result<DynamicValue, String> {
        match &self.kind {
            Projection::Reference(path) => {
                let mut source = entry.clone();
                for step in path {
                    source = Rc::new(
                        source
                            .project_native_step(*step)?
                            .ok_or("iterator field has no native path")?,
                    );
                }
                super::super::runtime_layouts::encode_reference(
                    Rc::new(source.reborrow(false)?),
                    self.layout.clone(),
                )
            }
            Projection::Tuple(fields) => DynamicValue::record(
                self.layout.clone(),
                fields
                    .iter()
                    .map(|field| field.project(entry))
                    .collect::<Result<_, _>>()?,
            ),
        }
    }
}
