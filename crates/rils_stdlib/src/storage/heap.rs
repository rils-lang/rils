//! Heap operations over native and dynamic sequence storage.
use crate::stdlib::{collections::BinaryHeapIntoIter, option::Option as RilsOption};
use std::collections::BinaryHeap;

pub trait SequenceHeap<T> {
    type WriteOutput;
    type PopOutput;
    fn push(&mut self, value: T) -> Self::WriteOutput;
    fn pop(&mut self) -> Self::PopOutput;
}
impl<T: Ord> SequenceHeap<T> for BinaryHeap<T> {
    type WriteOutput = ();
    type PopOutput = RilsOption<T>;
    fn push(&mut self, value: T) {
        BinaryHeap::push(self, value);
    }
    fn pop(&mut self) -> Self::PopOutput {
        BinaryHeap::pop(self).map_or(RilsOption::None, RilsOption::Some)
    }
}
impl<T> super::SequenceRead for BinaryHeap<T> {
    fn len(&self) -> usize {
        BinaryHeap::len(self)
    }
}
impl<T> super::SequenceClear for BinaryHeap<T> {
    type ClearOutput = ();
    fn clear(&mut self) {
        BinaryHeap::clear(self);
    }
}
impl<T: Ord + Clone> super::SequenceClone for BinaryHeap<T> {
    type CloneOutput = RilsOption<T>;
    fn front_cloned(&self) -> Self::CloneOutput {
        self.peek()
            .cloned()
            .map_or(RilsOption::None, RilsOption::Some)
    }
    fn back_cloned(&self) -> Self::CloneOutput {
        self.as_slice()
            .last()
            .cloned()
            .map_or(RilsOption::None, RilsOption::Some)
    }
}
impl<T> super::SequenceIntoIter for BinaryHeap<T> {
    type Item = T;
    type IntoIter = BinaryHeapIntoIter<T>;
    fn into_iter(self) -> Self::IntoIter {
        IntoIterator::into_iter(self).into()
    }
}
impl<T> super::SequenceIter for BinaryHeap<T> {
    type IterOutput<'a>
        = crate::stdlib::iterator::Iter<&'a T>
    where
        Self: 'a;
    fn iter(&self) -> Self::IterOutput<'_> {
        crate::stdlib::iterator::Iter::from(BinaryHeap::iter(self).collect::<Vec<_>>())
    }
}

impl<T: Ord> super::SequenceNew for BinaryHeap<T> {
    fn new() -> Self {
        BinaryHeap::new()
    }
}
