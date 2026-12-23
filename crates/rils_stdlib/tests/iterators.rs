use rils_stdlib::stdlib::{iterator::Iter, string::String as RilsString};

#[test]
fn owned_and_borrowed_rust_iterator_adapters_advance_in_order() {
    let mut owned = Iter::from(vec![1, 2]);
    assert_eq!(owned.next(), Some(1));
    assert_eq!(owned.next(), Some(2));
    assert_eq!(owned.next(), None);

    let mut borrowed = Iter::from(vec![3, 4]);
    assert_eq!(borrowed.next(), Some(3));
    assert_eq!(borrowed.next(), Some(4));
    assert_eq!(borrowed.next(), None);
}

#[test]
fn string_owned_mutation_methods_match_rust() {
    let mut text = RilsString::from("é");
    text.push('\n');
    text.push_str("third");
    assert_eq!(text.as_str(), "é\nthird");
    text.clear();
    assert_eq!(text.as_str(), "");
}
