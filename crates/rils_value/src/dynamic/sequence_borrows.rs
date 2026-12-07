//! Sparse lexical leases. Unborrowed elements require no per-element counters.
use std::{
    cell::{Cell, OnceCell, RefCell},
    collections::BTreeMap,
    rc::{Rc, Weak},
};

pub struct SequenceBorrowLedger {
    length: Cell<usize>,
    references: RefCell<BTreeMap<usize, Weak<()>>>,
    iterators: OnceCell<Rc<Cell<usize>>>,
    mut_iterators: OnceCell<Rc<Cell<usize>>>,
}

pub struct SequenceItemLease {
    _owner: Rc<()>,
}
pub struct SequenceIteratorLease(Rc<Cell<usize>>);

impl Drop for SequenceIteratorLease {
    fn drop(&mut self) {
        self.0.set(self.0.get() - 1);
    }
}

impl SequenceBorrowLedger {
    pub fn new(length: usize) -> Self {
        Self {
            length: Cell::new(length),
            references: RefCell::new(BTreeMap::new()),
            iterators: OnceCell::new(),
            mut_iterators: OnceCell::new(),
        }
    }
    pub fn reference(&self, index: usize) -> Result<SequenceItemLease, String> {
        self.check_index(index)?;
        let mut references = self
            .references
            .try_borrow_mut()
            .map_err(|_| "sequence references are already accessed")?;
        references.retain(|_, owner| owner.strong_count() > 0);
        let owner = references
            .get(&index)
            .and_then(Weak::upgrade)
            .unwrap_or_else(|| {
                let owner = Rc::new(());
                references.insert(index, Rc::downgrade(&owner));
                owner
            });
        Ok(SequenceItemLease { _owner: owner })
    }
    pub fn begin_iteration(&self) -> Result<SequenceIteratorLease, String> {
        if self
            .mut_iterators
            .get()
            .is_some_and(|count| count.get() > 0)
        {
            return Err(
                "cannot immutably iterate a sequence while it is mutably borrowed by an iterator"
                    .into(),
            );
        }
        let iterators = self.iterators.get_or_init(|| Rc::new(Cell::new(0)));
        iterators.set(
            iterators
                .get()
                .checked_add(1)
                .ok_or("too many sequence iterators")?,
        );
        Ok(SequenceIteratorLease(iterators.clone()))
    }
    pub fn begin_mut_iteration(&self) -> Result<SequenceIteratorLease, String> {
        if self.has_active() {
            return Err("cannot mutably iterate a sequence while it is already borrowed".into());
        }
        let mut_iterators = self.mut_iterators.get_or_init(|| Rc::new(Cell::new(0)));
        mut_iterators.set(
            mut_iterators
                .get()
                .checked_add(1)
                .ok_or("too many sequence iterators")?,
        );
        Ok(SequenceIteratorLease(mut_iterators.clone()))
    }
    pub fn has_active(&self) -> bool {
        self.iterators.get().is_some_and(|count| count.get() > 0)
            || self
                .mut_iterators
                .get()
                .is_some_and(|count| count.get() > 0)
            || self.references.try_borrow().map_or(true, |references| {
                references.values().any(|owner| owner.strong_count() > 0)
            })
    }
    pub fn check_structural_mutation(&self) -> Result<(), String> {
        if self.has_active() {
            Err("cannot structurally mutate a sequence while an element is referenced".into())
        } else {
            Ok(())
        }
    }
    pub fn check_element_write(&self, index: usize) -> Result<(), String> {
        self.check_index(index)?;
        if self.iterators.get().is_some_and(|count| count.get() > 0) {
            Err("cannot mutate a sequence element while it is borrowed by an iterator".into())
        } else {
            Ok(())
        }
    }
    pub fn check_element_replace(&self, index: usize) -> Result<(), String> {
        self.check_element_write(index)?;
        let references = self
            .references
            .try_borrow()
            .map_err(|_| "sequence references are already accessed")?;
        if references
            .get(&index)
            .is_some_and(|owner| owner.strong_count() > 0)
        {
            Err(format!(
                "cannot replace element {index} while it is referenced"
            ))
        } else {
            Ok(())
        }
    }
    /// Publish the size after a completed structural change.
    pub fn set_length(&self, length: usize) -> Result<(), String> {
        self.check_structural_mutation()?;
        self.references.borrow_mut().clear();
        self.length.set(length);
        Ok(())
    }
    fn check_index(&self, index: usize) -> Result<(), String> {
        if index >= self.length.get() {
            Err(format!("sequence index {index} is out of bounds"))
        } else {
            Ok(())
        }
    }
}
