//! Native value storage shared by Rils execution backends.

mod dynamic;
mod native;
mod storage;

pub use dynamic::{
    CompactDynamicObject, DynamicCallContext, DynamicField, DynamicLayout, DynamicObject,
    DynamicPathLease, DynamicPathStep, DynamicProjection, DynamicSlot, DynamicType, DynamicValue,
    DynamicValueMut, DynamicValueRef, IndexedView, OwnedElements, SequenceBorrowLedger,
    SequenceItemLease, SequenceIteratorLease,
};
pub use native::{NativeCallContext, NativeChildren, NativeLeafRef, NativeObject, NativeType};
