//! Interior-mutable value cell.

use rils_stdlib_macros::decl_rils;

#[decl_rils(core::cell)]
mod native {
    /// A single-threaded interior-mutable value cell.
    #[rils_struct]
    pub struct Cell<T, #[rils_storage(slot(T), rils_stdlib::stdlib::cell::Cell)] S = std::cell::Cell<T>>(
        S,
        std::marker::PhantomData<T>,
    );

    impl<T, S> Cell<T, S> {
        pub fn with_storage(storage: S) -> Self {
            Self(storage, std::marker::PhantomData)
        }

        pub fn into_storage(self) -> S {
            self.0
        }
    }

    impl<T> std::ops::Deref for Cell<T> {
        type Target = std::cell::Cell<T>;

        fn deref(&self) -> &Self::Target {
            &self.0
        }
    }

    impl<T> std::ops::DerefMut for Cell<T> {
        fn deref_mut(&mut self) -> &mut Self::Target {
            &mut self.0
        }
    }

    impl<T, S: rils_stdlib::storage::SlotNew<T>> Cell<T, S> {
        /// Creates a cell containing a value.
        #[export_rils]
        #[rils_return(Self)]
        pub fn new(value: T) -> S::NewOutput<Self> {
            S::new(value, Self::with_storage)
        }
    }

    #[rils_where(T: Copy)]
    impl<T, S: rils_stdlib::storage::SlotCopy<T>> Cell<T, S> {
        /// Copies the current value.
        #[export_rils]
        #[rils_return(T)]
        pub fn get(&self) -> S::CopyOutput {
            self.0.copy()
        }
    }

    impl<T, S: rils_stdlib::storage::SlotReplace<T>> Cell<T, S> {
        /// Replaces the current value.
        #[export_rils]
        #[rils_return(())]
        pub fn set(&self, value: T) -> S::ReplaceOutput<()> {
            self.0.replace(value, drop)
        }

        /// Replaces and returns the previous value.
        #[export_rils]
        #[rils_return(T)]
        pub fn replace(&self, value: T) -> S::ReplaceOutput<T> {
            self.0.replace(value, std::convert::identity)
        }
    }

    /// A dynamically borrow-checked interior-mutable value.
    #[rils_struct]
    pub struct RefCell<
        T,
        #[rils_storage(slot(T), rils_stdlib::stdlib::cell::RefCell)] S = std::cell::RefCell<T>,
    >(S, std::marker::PhantomData<T>);

    impl<T, S> RefCell<T, S> {
        pub fn with_storage(storage: S) -> Self {
            Self(storage, std::marker::PhantomData)
        }

        pub fn into_storage(self) -> S {
            self.0
        }
    }

    impl<T> std::ops::Deref for RefCell<T> {
        type Target = std::cell::RefCell<T>;

        fn deref(&self) -> &Self::Target {
            &self.0
        }
    }

    impl<T> std::ops::DerefMut for RefCell<T> {
        fn deref_mut(&mut self) -> &mut Self::Target {
            &mut self.0
        }
    }

    impl<T, S: rils_stdlib::storage::SlotNew<T>> RefCell<T, S> {
        /// Creates a dynamically checked cell.
        #[export_rils]
        #[rils_return(Self)]
        pub fn new(value: T) -> S::NewOutput<Self> {
            S::new(value, Self::with_storage)
        }
    }

    impl<T, S: rils_stdlib::storage::SlotBorrow<T>> RefCell<T, S> {
        /// Borrows the contained value for reading.
        #[export_rils]
        #[rils_return(&T)]
        pub fn borrow(&self) -> S::BorrowOutput<'_> {
            self.0.borrow()
        }

        /// Borrows the contained value for writing.
        #[export_rils]
        #[rils_return(&mut T)]
        pub fn borrow_mut(&self) -> S::BorrowMutOutput<'_> {
            self.0.borrow_mut()
        }
    }

    impl<T, S: rils_stdlib::storage::SlotReplace<T>> RefCell<T, S> {
        /// Replaces and returns the previous value.
        #[export_rils]
        #[rils_return(T)]
        pub fn replace(&self, value: T) -> S::ReplaceOutput<T> {
            self.0.replace(value, std::convert::identity)
        }
    }

    impl<T> RefCell<T> {
        pub fn get(&mut self) -> &mut T {
            self.0.get_mut()
        }
    }
}

pub use native::{Cell, RefCell};
