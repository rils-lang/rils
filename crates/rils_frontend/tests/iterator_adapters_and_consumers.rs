use rils_frontend::analysis::analyze;

fn diagnostics(source: &str) -> Vec<String> {
    analyze(source)
        .expect("fixture should lex and parse")
        .diagnostics
        .into_iter()
        .map(|d| {
            let snippet = source.get(d.span.start..d.span.end).unwrap_or("");
            format!("{} @ `{}`", d.message, snippet)
        })
        .collect()
}

#[test]
fn iterator_adapters_consumers_sum_and_mut_self_accept_valid_programs() {
    let source = r#"
use core::collections::{BTreeMap, HashMap, HashSet};
use core::iter::Sum;

#[derive(Copy, Clone, PartialEq, Eq)]
struct Tag {
    id: i32,
}

#[derive(Clone, PartialEq, Eq)]
struct Boxed {
    name: string,
}

struct Bag {
    items: Vec<i32>,
}

impl IntoIterator for Bag {
    type Item = i32;
    type IntoIter = core::iter::Iter<i32>;
    fn into_iter(self) -> core::iter::Iter<i32> {
        self.items.into_iter()
    }
}

struct Acc {
    total: i32,
}

impl Sum for Acc {
    fn sum<I: Iterator<Item = Acc>>(iter: I) -> Acc {
        let mut total = 0;
        for a in iter {
            total = total + a.total;
        }
        Acc { total: total }
    }
}

fn copy_all<T: Copy, I: Iterator<Item = &T>>(it: I) -> Vec<T> {
    it.copied().collect()
}

fn sum_all<I: Iterator<Item = i32>>(it: I) -> i32 {
    it.sum()
}

fn expand_pair(x: i32) -> Vec<i32> {
    vec![x, x * 10]
}

fn lt_four(x: &i32) -> bool {
    *x < 4
}

fn add_i32(a: i32, b: i32) -> i32 {
    a + b
}

fn is_even_ref(x: &i32) -> bool {
    *x % 2 == 0
}

fn gt_one_ref(x: &i32) -> bool {
    *x > 1
}

fn key_is_one(p: &(i32, i32)) -> bool {
    p.0 == 1
}

fn eq_two(x: i32) -> bool {
    x == 2
}

fn eq_three_ref(x: &i32) -> bool {
    *x == 3
}

fn map_four(x: i32) -> Option<i32> {
    if x == 4 { Some(x * 10) } else { None }
}

fn eq_five(x: i32) -> bool {
    x == 5
}

fn gt_zero(x: i32) -> bool {
    x > 0
}

fn eq_one(x: i32) -> bool {
    x == 1
}

fn check_all() -> bool {
    let a = vec![1, 2, 3];
    let b = vec![10, 20];
    let zipped: Vec<(i32, i32)> = a.into_iter().zip(b).collect();
    let chained: Vec<i32> = [1, 2].into_iter().chain(vec![3, 4]).collect();
    let flat_mapped: Vec<i32> = [1, 2].into_iter().flat_map(expand_pair).collect();
    let flattened: Vec<i32> = vec![vec![1, 2], vec![3]].into_iter().flatten().collect();
    let bag_flat: Vec<i32> = vec![Bag { items: vec![1] }].into_iter().flatten().collect();

    let tw: Vec<i32> = [1, 2, 5, 1].into_iter().take_while(lt_four).collect();
    let sw: Vec<i32> = [1, 2, 5, 1].into_iter().skip_while(lt_four).collect();

    let nums = vec![1, 2, 3];
    let copied_nums: Vec<i32> = nums.iter().copied().collect();
    let copied_generic: Vec<i32> = copy_all(nums.iter());
    let tags = vec![Tag { id: 1 }];
    let copied_tags: Vec<Tag> = tags.iter().copied().collect();

    let boxes = vec![Boxed { name: "hi".to_string() }];
    let cloned_boxes: Vec<Boxed> = boxes.iter().cloned().collect();

    let lo: Option<i32> = [3, 1, 2].into_iter().min();
    let hi: Option<i32> = [3, 1, 2].into_iter().max();
    let total_owned: i32 = [1, 2, 3].into_iter().sum();
    let total_ref: i32 = nums.iter().sum();
    let total_generic: i32 = sum_all([4, 5].into_iter());
    let total_f64: f64 = [1.5f64, 2.5f64].into_iter().sum();
    let total_custom: Acc = vec![Acc { total: 2 }, Acc { total: 3 }].into_iter().sum();

    let reduced: Option<i32> = [1, 2, 3].into_iter().reduce(add_i32);
    let (evens, odds): (Vec<i32>, Vec<i32>) = [1, 2, 3, 4].into_iter().partition(is_even_ref);
    let (h1, h2): (HashSet<i32>, HashSet<i32>) = [1, 2, 3].into_iter().partition(gt_one_ref);
    let (m1, m2): (BTreeMap<i32, i32>, BTreeMap<i32, i32>) =
        vec![(1, 10), (2, 20)].into_iter().partition(key_is_one);

    // &mut self resumable consumers + temporary auto-borrow + UFCS
    let mut it = [1, 2, 3, 4, 5].into_iter();
    let found_any = it.any(eq_two);
    let found_next = it.find(eq_three_ref);
    let found_mapped: Option<i32> = it.find_map(map_four);
    let pos = it.position(eq_five);
    let all_left = it.all(gt_zero);
    let temp_any = [1, 2, 3].into_iter().any(eq_two);
    let mut it2 = [1, 2].into_iter();
    let ufcs_any = Iterator::any(&mut it2, eq_one);

    let mut hm: HashMap<string, i32> = HashMap::new();
    hm.insert("k".to_string(), 7);
    let hm_sum: i32 = hm.values().sum();

    zipped.len() + chained.len() + flat_mapped.len() + flattened.len() + bag_flat.len()
        + tw.len() + sw.len() + copied_nums.len() + copied_generic.len()
        + copied_tags.len() + cloned_boxes.len() + evens.len() + odds.len()
        + h1.len() + h2.len() + m1.len() + m2.len() > 0usize
        && lo.is_some() && hi.is_some() && reduced.is_some()
        && found_any && found_next.is_some() && found_mapped.is_some() && pos.is_some()
        && all_left && temp_any && ufcs_any
        && total_owned + total_ref + total_generic + total_custom.total + hm_sum > 0
        && total_f64 > 0.0f64
}
"#;
    let diags = diagnostics(source);
    assert!(diags.is_empty(), "expected no diagnostics, got: {diags:#?}");
}

#[test]
fn iterator_unsatisfied_bounds_and_invalid_item_shapes_are_rejected() {
    let cases = [
        (
            "min on f64 (not Ord)",
            "fn f() { let _ = [1.0f64, 2.0f64].into_iter().min(); }",
            "Ord",
        ),
        (
            "max on non-Ord struct",
            "struct Plain { x: i32 } fn f(v: Vec<Plain>) { let _ = v.into_iter().max(); }",
            "Ord",
        ),
        (
            "flatten on non-IntoIterator item",
            "fn f() { let _ = [1, 2].into_iter().flatten(); }",
            "IntoIterator",
        ),
        (
            "copied on owned items (not &T)",
            "fn f() { let _ = [1, 2].into_iter().copied(); }",
            "&T",
        ),
        (
            "copied on &mut T items",
            "fn f() { let mut v = vec![1, 2]; let _ = v.iter_mut().copied(); }",
            "&T",
        ),
        (
            "copied on non-Copy &string",
            "fn f(v: Vec<string>) { let _ = v.iter().copied(); }",
            "Copy",
        ),
        (
            "cloned on owned items (not &T)",
            "fn f() { let _ = [1, 2].into_iter().cloned(); }",
            "&T",
        ),
        (
            "cloned on &mut T items",
            "fn f() { let mut v = vec![1, 2]; let _ = v.iter_mut().cloned(); }",
            "&T",
        ),
        (
            "cloned on non-Clone &Plain",
            "struct Plain { x: i32 } fn f(v: Vec<Plain>) { let _ = v.iter().cloned(); }",
            "Clone",
        ),
        (
            "zip with non-IntoIterator",
            "fn f() { let _ = [1, 2].into_iter().zip(42); }",
            "IntoIterator",
        ),
        (
            "chain with mismatched item type",
            r#"fn f() { let _ = [1, 2].into_iter().chain(["a", "b"]); }"#,
            "IntoIterator",
        ),
        (
            "flat_map returning non-IntoIterator",
            "fn inc(x: i32) -> i32 { x + 1 } fn f() { let _ = [1, 2].into_iter().flat_map(inc); }",
            "IntoIterator",
        ),
        (
            "sum on unsupported type string",
            r#"fn f(v: Vec<string>) { let _: string = v.into_iter().sum(); }"#,
            "Sum",
        ),
        (
            "partition into non-Extend type",
            "struct NotCol { x: i32 } impl Default for NotCol { fn default() -> Self { NotCol { x: 0 } } } fn gt0(x: &i32) -> bool { *x > 0 } fn f() { let (_, _): (NotCol, NotCol) = [1, 2].into_iter().partition(gt0); }",
            "Extend",
        ),
    ];

    for (label, source, expected) in cases {
        let diags = diagnostics(source);
        assert!(
            diags.iter().any(|m| m.contains(expected)),
            "[{label}] expected diagnostic containing `{expected}`, got: {diags:#?}"
        );
    }
}

#[test]
fn iterator_mut_self_alignment_and_borrow_escape_rules_are_enforced() {
    let cases = [
        (
            "any on immutable local iterator",
            "fn p(x: i32) -> bool { x == 1 } fn f() { let it = [1, 2].into_iter(); let _ = it.any(p); }",
            "mutable",
        ),
        (
            "all on immutable local iterator",
            "fn p(x: i32) -> bool { x > 0 } fn f() { let it = [1, 2].into_iter(); let _ = it.all(p); }",
            "mutable",
        ),
        (
            "find on immutable local iterator",
            "fn p(x: &i32) -> bool { *x == 1 } fn f() { let it = [1, 2].into_iter(); let _ = it.find(p); }",
            "mutable",
        ),
        (
            "find_map on immutable local iterator",
            "fn p(x: i32) -> Option<i32> { Some(x) } fn f() { let it = [1, 2].into_iter(); let _: Option<i32> = it.find_map(p); }",
            "mutable",
        ),
        (
            "position on immutable local iterator",
            "fn p(x: i32) -> bool { x == 1 } fn f() { let it = [1, 2].into_iter(); let _ = it.position(p); }",
            "mutable",
        ),
        (
            "UFCS Iterator::any without &mut",
            "fn p(x: i32) -> bool { x == 1 } fn f() { let it = [1, 2].into_iter(); let _ = Iterator::any(it, p); }",
            "&mut",
        ),
        (
            "escaping copied lazy iterator over local Vec",
            "fn bad() -> core::iter::Iter<i32> { let v = vec![1, 2]; v.iter().copied() }",
            "cannot be returned",
        ),
        (
            "escaping cloned lazy iterator over local Vec",
            "fn bad() -> core::iter::Iter<string> { let v = vec![\"a\".to_string()]; v.iter().cloned() }",
            "cannot be returned",
        ),
        (
            "mutating Vec while copied lazy iterator is alive",
            "fn bad() { let mut v = vec![1, 2]; let mut it = v.iter().copied(); v.push(3); let _ = it.next(); }",
            "borrowed",
        ),
        (
            "escaping zipped iterator borrowing local Vec",
            "fn bad(a: Vec<i32>) -> core::iter::Iter<(i32, &i32)> { let b = vec![1, 2]; a.into_iter().zip(b.iter()) }",
            "cannot be returned",
        ),
        (
            "FnOnce rejected by take_while",
            "fn bad(s: string) { fn once_pred(_x: &i32) -> bool { let _u = s; true } let _ = [1, 2].into_iter().take_while(once_pred); }",
            "FnMut",
        ),
        (
            "FnOnce rejected by reduce",
            "fn bad(s: string) { fn once_fold(a: i32, b: i32) -> i32 { let _u = s; a + b } let _ = [1, 2].into_iter().reduce(once_fold); }",
            "FnMut",
        ),
    ];

    for (label, source, expected) in cases {
        let diags = diagnostics(source);
        assert!(
            diags
                .iter()
                .any(|m| m.to_lowercase().contains(&expected.to_lowercase())),
            "[{label}] expected diagnostic containing `{expected}`, got: {diags:#?}"
        );
    }
}
