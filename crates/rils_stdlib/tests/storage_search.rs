use std::{cell::Cell, rc::Rc};

use rils_stdlib::stdlib::collections::vector::Vec as RilsVec;

struct Digit {
    value: i32,
    comparisons: Rc<Cell<usize>>,
}

impl PartialEq for Digit {
    fn eq(&self, other: &Self) -> bool {
        self.comparisons.set(self.comparisons.get() + 1);
        self.value % 10 == other.value % 10
    }
}

#[test]
fn rust_sequence_backend_uses_declared_equality_and_stops_at_first_match() {
    let comparisons = Rc::new(Cell::new(0));
    let item = |value| Digit {
        value,
        comparisons: comparisons.clone(),
    };
    let values = RilsVec::with_storage(vec![item(11), item(12), item(13)]);
    assert!(values.contains(&item(21)));
    assert_eq!(comparisons.get(), 1);
    assert!(!values.contains(&item(24)));
    assert_eq!(comparisons.get(), 4);
}
