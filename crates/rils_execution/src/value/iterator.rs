use std::rc::Rc;

use rils_value::{DynamicValue, SequenceIteratorLease};

use crate::types::Type;

use super::record_codec::NativeRecordCodec;
use super::{ReferenceValue, storage::PreparedOption};

#[path = "iterator/cursor.rs"]
mod cursor;
#[path = "iterator/native.rs"]
mod native;
pub use cursor::NativeCursor;

#[path = "iterator/projection.rs"]
mod projection;
pub(crate) use projection::BorrowedIteratorProjection;
use projection::PreparedProjection;

pub struct BorrowedIndexedIteratorValue {
    pub source: Rc<ReferenceValue>,
    pub storage: IndexedIteratorStorage,
    pub index: std::cell::Cell<usize>,
    pub length: usize,
    pub element_type: Type,
    projection: PreparedProjection,
    pub iterator_type: Type,
    native_codec: Rc<NativeRecordCodec>,
    next_output: Rc<PreparedOption>,
}

pub enum IndexedIteratorStorage {
    NativeArray,
    Native {
        ledger: Rc<rils_value::SequenceBorrowLedger>,
        _lease: SequenceIteratorLease,
    },
}

impl BorrowedIndexedIteratorValue {
    pub(crate) fn new(
        source: Rc<ReferenceValue>,
        storage: IndexedIteratorStorage,
        length: usize,
        element_type: Type,
        projection: BorrowedIteratorProjection,
        iterator_type: Type,
        native_codec: Rc<NativeRecordCodec>,
    ) -> Result<Self, String> {
        let projection = projection.prepare(&native_codec)?;
        let next_output = Rc::new(PreparedOption::from_shared_layout(
            projection.layout.clone(),
            native_codec.clone(),
        )?);
        Ok(Self {
            source,
            storage,
            index: std::cell::Cell::new(0),
            length,
            element_type,
            projection,
            iterator_type,
            native_codec,
            next_output,
        })
    }

    pub fn item_type(&self) -> Type {
        self.projection.layout.rils_type().clone()
    }

    pub(crate) fn output_plan(&self) -> Rc<PreparedOption> {
        self.next_output.clone()
    }

    pub(crate) fn codec(&self) -> Rc<NativeRecordCodec> {
        self.native_codec.clone()
    }

    pub(crate) fn next_native(&self) -> Result<Option<DynamicValue>, String> {
        match &self.storage {
            IndexedIteratorStorage::NativeArray => {
                self.source.with_native_view(|view| {
                    if !matches!(view.layout()?.rils_type(), Type::Array { element, length } if **element == self.element_type && *length == self.length) {
                        return Err("iterator source has been replaced".into());
                    }
                    Ok::<_, String>(())
                })??;
            }
            IndexedIteratorStorage::Native { ledger, .. } => {
                let current = self
                    .source
                    .with_native_view(|view| view.sequence_borrows())??;
                if !Rc::ptr_eq(ledger, &current) {
                    return Err("iterator source has been replaced".into());
                }
            }
        }
        let index = self.index.get();
        if index >= self.length {
            return Ok(None);
        }
        let entry = Rc::new(
            self.source
                .project_native_index_with_codec(index, Some(self.native_codec.clone()))?
                .ok_or("iterator element has no native path")?,
        );
        let item = self.projection.project(&entry)?;
        self.index.set(index + 1);
        Ok(Some(item))
    }
}
