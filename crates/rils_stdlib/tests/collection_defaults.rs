use rils_stdlib::{
    stdlib::collections::{
        BTreeMap, BTreeSet, BinaryHeap, HashMap, HashSet, HeapElement, VecDeque, vector::Vec,
    },
    storage::OwnedSequence,
};
use rils_value::DynamicValue;

// Empty collections do not require their elements or keys to implement Default.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct NoDefault;
impl HeapElement for NoDefault {}

#[test]
fn rust_collection_defaults_do_not_construct_elements() {
    for (name, empty) in [
        ("Vec", Vec::<NoDefault>::default().is_empty()),
        ("VecDeque", VecDeque::<NoDefault>::default().is_empty()),
        ("BinaryHeap", BinaryHeap::<NoDefault>::default().is_empty()),
        (
            "HashMap",
            HashMap::<NoDefault, NoDefault>::default().is_empty(),
        ),
        ("HashSet", HashSet::<NoDefault>::default().is_empty()),
        (
            "BTreeMap",
            BTreeMap::<NoDefault, NoDefault>::default().is_empty(),
        ),
        ("BTreeSet", BTreeSet::<NoDefault>::default().is_empty()),
    ] {
        assert!(empty, "{name}");
    }
}

#[test]
fn the_same_default_bodies_construct_owned_dynamic_storage() {
    for (name, storage) in [
        (
            "Vec",
            Vec::<DynamicValue, OwnedSequence>::default().into_storage(),
        ),
        (
            "VecDeque",
            VecDeque::<DynamicValue, OwnedSequence>::default().into_storage(),
        ),
        (
            "BinaryHeap",
            BinaryHeap::<DynamicValue, OwnedSequence>::default().into_storage(),
        ),
        (
            "HashMap",
            HashMap::<DynamicValue, DynamicValue, OwnedSequence>::default().into_storage(),
        ),
        (
            "HashSet",
            HashSet::<DynamicValue, OwnedSequence>::default().into_storage(),
        ),
        (
            "BTreeMap",
            BTreeMap::<DynamicValue, DynamicValue, OwnedSequence>::default().into_storage(),
        ),
        (
            "BTreeSet",
            BTreeSet::<DynamicValue, OwnedSequence>::default().into_storage(),
        ),
    ] {
        assert!(storage.into_elements().is_empty(), "{name}");
    }
}
