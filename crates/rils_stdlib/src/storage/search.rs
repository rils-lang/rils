//! Equality queries over projected sequence elements.
mod context;
pub use context::search_contains;

pub trait SequenceSearch<T> {
    type SearchOutput;
    fn contains(&self, value: &T) -> Self::SearchOutput;
}

impl<T: PartialEq> SequenceSearch<T> for std::vec::Vec<T> {
    type SearchOutput = bool;
    fn contains(&self, value: &T) -> bool {
        self.as_slice().contains(value)
    }
}
