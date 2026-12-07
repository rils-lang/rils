//! Single-value storage capabilities used by declaration-owned method bodies.

use rils_value::{DynamicProjection, DynamicSlot, DynamicValue};

/// Construct storage, retaining the backend's failure model when wrapping it.
pub trait SlotNew<T>: Sized {
    type NewOutput<R>;
    fn new<R>(value: T, wrap: impl FnOnce(Self) -> R) -> Self::NewOutput<R>;
}

/// Replace one owned value and transform the previous value after replacement.
/// Dynamic backends may defer the output until their declaration context is
/// published, including any destructor called by the method body's transform.
pub trait SlotReplace<T> {
    type ReplaceOutput<R>;
    fn replace<R>(&self, value: T, output: fn(T) -> R) -> Self::ReplaceOutput<R>;
}

/// The real method body chooses the transform, while the runtime chooses the
/// point at which its new storage metadata is visible to output callbacks.
#[must_use = "publish the replacement context before finishing its output"]
pub struct PendingSlotOutput<R> {
    previous: DynamicValue,
    output: fn(DynamicValue) -> R,
}

impl<R> PendingSlotOutput<R> {
    /// Execute the method body's transform once. Dropping an unfinished output
    /// still releases its previous value, but never invokes the transform.
    pub fn finish(self) -> R {
        (self.output)(self.previous)
    }
}

/// Copy the stored value only when its backend supports Copy semantics.
pub trait SlotCopy<T> {
    type CopyOutput;
    fn copy(&self) -> Self::CopyOutput;
}

/// Consume the slot and return its contained value.
pub trait SlotIntoInner<T>: Sized {
    type IntoInnerOutput;
    fn into_inner(self) -> Self::IntoInnerOutput;
}

/// Project a stored value without choosing a borrow representation for the backend.
pub trait SlotBorrow<T> {
    type BorrowOutput<'a>
    where
        Self: 'a;
    type BorrowMutOutput<'a>
    where
        Self: 'a;

    fn borrow(&self) -> Self::BorrowOutput<'_>;
    fn borrow_mut(&self) -> Self::BorrowMutOutput<'_>;
}

impl<T> SlotNew<T> for std::cell::Cell<T> {
    type NewOutput<R> = R;
    fn new<R>(value: T, wrap: impl FnOnce(Self) -> R) -> R {
        wrap(Self::new(value))
    }
}

impl<T> SlotReplace<T> for std::cell::Cell<T> {
    type ReplaceOutput<R> = R;
    fn replace<R>(&self, value: T, output: fn(T) -> R) -> R {
        output(std::cell::Cell::replace(self, value))
    }
}

impl<T: Copy> SlotCopy<T> for std::cell::Cell<T> {
    type CopyOutput = T;
    fn copy(&self) -> T {
        self.get()
    }
}

impl<T> SlotNew<T> for std::cell::RefCell<T> {
    type NewOutput<R> = R;
    fn new<R>(value: T, wrap: impl FnOnce(Self) -> R) -> R {
        wrap(Self::new(value))
    }
}

impl<T> SlotReplace<T> for std::cell::RefCell<T> {
    type ReplaceOutput<R> = R;
    fn replace<R>(&self, value: T, output: fn(T) -> R) -> R {
        output(std::cell::RefCell::replace(self, value))
    }
}

impl<T> SlotBorrow<T> for std::cell::RefCell<T> {
    type BorrowOutput<'a>
        = std::cell::Ref<'a, T>
    where
        Self: 'a;
    type BorrowMutOutput<'a>
        = std::cell::RefMut<'a, T>
    where
        Self: 'a;

    fn borrow(&self) -> Self::BorrowOutput<'_> {
        std::cell::RefCell::borrow(self)
    }
    fn borrow_mut(&self) -> Self::BorrowMutOutput<'_> {
        std::cell::RefCell::borrow_mut(self)
    }
}

impl<T> SlotNew<T> for std::boxed::Box<T> {
    type NewOutput<R> = R;
    fn new<R>(value: T, wrap: impl FnOnce(Self) -> R) -> R {
        wrap(Self::new(value))
    }
}

impl<T> SlotIntoInner<T> for std::boxed::Box<T> {
    type IntoInnerOutput = T;
    fn into_inner(self) -> T {
        *self
    }
}

impl SlotNew<DynamicValue> for DynamicSlot {
    type NewOutput<R> = Result<R, String>;
    fn new<R>(value: DynamicValue, wrap: impl FnOnce(Self) -> R) -> Result<R, String> {
        DynamicSlot::new(value).map(wrap)
    }
}

impl SlotReplace<DynamicValue> for DynamicSlot {
    type ReplaceOutput<R> = Result<PendingSlotOutput<R>, String>;
    fn replace<R>(
        &self,
        value: DynamicValue,
        output: fn(DynamicValue) -> R,
    ) -> Self::ReplaceOutput<R> {
        DynamicSlot::replace(self, value).map(|previous| PendingSlotOutput { previous, output })
    }
}

impl SlotCopy<DynamicValue> for DynamicSlot {
    type CopyOutput = Result<DynamicValue, String>;
    fn copy(&self) -> Self::CopyOutput {
        DynamicSlot::copy(self)
    }
}

impl SlotIntoInner<DynamicValue> for DynamicSlot {
    type IntoInnerOutput = Result<DynamicValue, String>;
    fn into_inner(self) -> Self::IntoInnerOutput {
        DynamicSlot::into_inner(self)
    }
}

impl SlotBorrow<DynamicValue> for DynamicSlot {
    type BorrowOutput<'a> = Result<DynamicProjection, String>;
    type BorrowMutOutput<'a> = Result<DynamicProjection, String>;

    fn borrow(&self) -> Self::BorrowOutput<'_> {
        self.project(false)
    }
    fn borrow_mut(&self) -> Self::BorrowMutOutput<'_> {
        self.project(true)
    }
}
