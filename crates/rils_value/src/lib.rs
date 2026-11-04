//! Native value storage shared by Rils execution backends.

mod dynamic;
mod native;
mod storage;

pub use dynamic::{
    CompactDynamicObject, DeferredLayout, DynamicCallContext, DynamicField, DynamicLayout,
    DynamicObject, DynamicPathLease, DynamicPathStep, DynamicProjection, DynamicSlot, DynamicType,
    DynamicValue, DynamicValueMut, DynamicValueRef, IndexedView, LayoutContext, LayoutDomain,
    LayoutSource, OwnedElements, SequenceBorrowLedger, SequenceItemLease, SequenceIteratorLease,
};
pub use native::{NativeCallContext, NativeChildren, NativeLeafRef, NativeObject, NativeType};
