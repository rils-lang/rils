use rils_frontend::analysis::analyze;

fn diagnostics(source: &str) -> Vec<String> {
    analyze(source)
        .unwrap()
        .diagnostics
        .into_iter()
        .map(|d| d.message)
        .collect()
}

#[test]
fn accepts_valid_collection_traits_and_helper_methods() {
    let source = r#"
        use core::collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap, HashSet};

        #[derive(Clone, PartialEq, Eq, Debug)]
        struct CollectionsBundle {
            hm: HashMap<string, i32>,
            bm: BTreeMap<i32, string>,
            hs: HashSet<string>,
            bs: BTreeSet<i32>,
        }

        #[derive(Clone, Debug)]
        struct HeapHolder {
            heap: BinaryHeap<i32>,
        }

        #[derive(Clone)]
        struct OnlyClone {
            id: i32,
        }

        #[derive(PartialEq, Eq)]
        struct OnlyEq {
            id: i32,
        }

        struct Plain {
            id: i32,
        }

        fn peek_from_param(h: &BinaryHeap<string>) -> Option<&string> {
            h.peek()
        }

        fn keep_plain_map(_k: &Plain, _v: &mut Plain) -> bool { true }
        fn keep_plain_set(_v: &Plain) -> bool { true }
        fn keep_non_empty(s: &string) -> bool { !s.is_empty() }

        fn run() {
            // Clone does not require Eq + Hash or Ord.
            let hm_c: HashMap<OnlyClone, OnlyClone> = HashMap::new();
            let _ = hm_c.clone();
            let bm_c: BTreeMap<OnlyClone, OnlyClone> = BTreeMap::new();
            let _ = bm_c.clone();
            let hs_c: HashSet<OnlyClone> = HashSet::new();
            let _ = hs_c.clone();
            let bs_c: BTreeSet<OnlyClone> = BTreeSet::new();
            let _ = bs_c.clone();
            let hp_c: BinaryHeap<OnlyClone> = BinaryHeap::new();
            let _ = hp_c.clone();

            // BTreeMap / BTreeSet PartialEq/Eq do not require Ord.
            let bm_e1: BTreeMap<OnlyEq, OnlyEq> = BTreeMap::new();
            let bm_e2: BTreeMap<OnlyEq, OnlyEq> = BTreeMap::new();
            let _ = bm_e1 == bm_e2;
            let bs_e1: BTreeSet<OnlyEq> = BTreeSet::new();
            let bs_e2: BTreeSet<OnlyEq> = BTreeSet::new();
            let _ = bs_e1 == bs_e2;

            // pop_first / pop_last require no trait bounds on K/V/T.
            let mut bm_plain: BTreeMap<Plain, Plain> = BTreeMap::new();
            let _ = bm_plain.pop_first();
            let _ = bm_plain.pop_last();
            let mut bs_plain: BTreeSet<Plain> = BTreeSet::new();
            let _ = bs_plain.pop_first();
            let _ = bs_plain.pop_last();

            // Map/Set retain require no Eq+Hash or Ord bounds.
            let mut hm_plain: HashMap<Plain, Plain> = HashMap::new();
            hm_plain.retain(keep_plain_map);
            bm_plain.retain(keep_plain_map);

            let mut hs_plain: HashSet<Plain> = HashSet::new();
            hs_plain.retain(keep_plain_set);
            bs_plain.retain(keep_plain_set);

            // Borrowing iterators and BinaryHeap::peek with NLL release.
            let mut m: HashMap<string, i32> = HashMap::new();
            m.insert("a".to_string(), 1);
            for k in m.keys() {
                let _n: usize = k.len();
            }
            for v in m.values() {
                let _x: i32 = *v;
            }
            for v in m.values_mut() {
                *v = *v + 1;
            }
            m.clear();

            let mut bm: BTreeMap<i32, string> = BTreeMap::new();
            bm.insert(1, "x".to_string());
            for k in bm.keys() {
                let _x: i32 = *k;
            }
            for v in bm.values() {
                let _n: usize = v.len();
            }
            for v in bm.values_mut() {
                v.push_str("!");
            }
            let _ = bm.pop_first();

            let mut h: BinaryHeap<string> = BinaryHeap::new();
            h.push("z".to_string());
            let top = h.peek();
            let _ = top;
            let _ = peek_from_param(&h);
            h.retain(keep_non_empty);
            let _ = h.pop();

            // Debug formatting on all five collections.
            let hs: HashSet<i32> = HashSet::new();
            let bs: BTreeSet<i32> = BTreeSet::new();
            let _ = format!("{:?} {:#?} {:?} {:?} {:?}", m, bm, hs, bs, h);
        }
    "#;
    let errors = diagnostics(source);
    assert!(errors.is_empty(), "unexpected diagnostics: {errors:?}");
}

#[test]
fn rejects_unsatisfied_collection_trait_and_method_bounds() {
    let cases = [
        (
            "BinaryHeap has no PartialEq",
            r#"
                use core::collections::BinaryHeap;
                fn bad(a: BinaryHeap<i32>, b: BinaryHeap<i32>) -> bool { a == b }
            "#,
            "PartialEq",
        ),
        (
            "HashMap::clone requires K: Clone",
            r#"
                use core::collections::HashMap;
                struct NoClone { x: i32 }
                fn bad(m: HashMap<NoClone, i32>) -> HashMap<NoClone, i32> { m.clone() }
            "#,
            "Clone",
        ),
        (
            "BTreeMap::clone requires V: Clone",
            r#"
                use core::collections::BTreeMap;
                struct NoClone { x: i32 }
                fn bad(m: BTreeMap<i32, NoClone>) -> BTreeMap<i32, NoClone> { m.clone() }
            "#,
            "Clone",
        ),
        (
            "HashSet::clone requires T: Clone",
            r#"
                use core::collections::HashSet;
                struct NoClone { x: i32 }
                fn bad(s: HashSet<NoClone>) -> HashSet<NoClone> { s.clone() }
            "#,
            "Clone",
        ),
        (
            "BTreeSet::clone requires T: Clone",
            r#"
                use core::collections::BTreeSet;
                struct NoClone { x: i32 }
                fn bad(s: BTreeSet<NoClone>) -> BTreeSet<NoClone> { s.clone() }
            "#,
            "Clone",
        ),
        (
            "BinaryHeap::clone requires T: Clone",
            r#"
                use core::collections::BinaryHeap;
                struct NoClone { x: i32 }
                fn bad(h: BinaryHeap<NoClone>) -> BinaryHeap<NoClone> { h.clone() }
            "#,
            "Clone",
        ),
        (
            "HashMap::eq requires K: Eq + Hash",
            r#"
                use core::collections::HashMap;
                #[derive(PartialEq, Eq)]
                struct NoHash { x: i32 }
                fn bad(a: HashMap<NoHash, i32>, b: HashMap<NoHash, i32>) -> bool { a == b }
            "#,
            "Hash",
        ),
        (
            "HashMap::eq requires V: PartialEq",
            r#"
                use core::collections::HashMap;
                struct NoEq { x: i32 }
                fn bad(a: HashMap<i32, NoEq>, b: HashMap<i32, NoEq>) -> bool { a == b }
            "#,
            "PartialEq",
        ),
        (
            "HashSet::eq requires T: Eq + Hash",
            r#"
                use core::collections::HashSet;
                #[derive(PartialEq, Eq)]
                struct NoHash { x: i32 }
                fn bad(a: HashSet<NoHash>, b: HashSet<NoHash>) -> bool { a == b }
            "#,
            "Hash",
        ),
        (
            "BTreeMap::eq requires V: PartialEq",
            r#"
                use core::collections::BTreeMap;
                struct NoEq { x: i32 }
                fn bad(a: BTreeMap<i32, NoEq>, b: BTreeMap<i32, NoEq>) -> bool { a == b }
            "#,
            "PartialEq",
        ),
        (
            "BTreeMap Debug requires Debug elements",
            r#"
                use core::collections::BTreeMap;
                struct NoDebug { x: i32 }
                fn bad(m: BTreeMap<i32, NoDebug>) -> string { format!("{:?}", m) }
            "#,
            "Debug",
        ),
        (
            "BTreeSet Debug requires Debug elements",
            r#"
                use core::collections::BTreeSet;
                struct NoDebug { x: i32 }
                fn bad(s: BTreeSet<NoDebug>) -> string { format!("{:?}", s) }
            "#,
            "Debug",
        ),
        (
            "BinaryHeap Debug requires Debug elements",
            r#"
                use core::collections::BinaryHeap;
                struct NoDebug { x: i32 }
                fn bad(h: BinaryHeap<NoDebug>) -> string { format!("{:?}", h) }
            "#,
            "Debug",
        ),
        (
            "BinaryHeap::retain requires T: Ord",
            r#"
                use core::collections::BinaryHeap;
                struct NoOrd { x: i32 }
                fn bad(mut h: BinaryHeap<NoOrd>) {
                    fn keep(_v: &NoOrd) -> bool { true }
                    h.retain(keep);
                }
            "#,
            "Ord",
        ),
    ];

    for (label, source, expected) in cases {
        let errors = diagnostics(source);
        assert!(
            errors.iter().any(|e| e.contains(expected)),
            "{label}: expected diagnostic containing `{expected}`, got {errors:?}"
        );
    }
}

#[test]
fn enforces_mutability_borrow_and_escape_rules_on_collection_methods() {
    let cases = [
        (
            "immutable map values_mut",
            r#"
                use core::collections::HashMap;
                fn bad(m: HashMap<i32, i32>) {
                    let _ = m.values_mut();
                }
            "#,
            "mutably",
        ),
        (
            "immutable btree pop_first",
            r#"
                use core::collections::BTreeMap;
                fn bad(m: BTreeMap<i32, i32>) {
                    let _ = m.pop_first();
                }
            "#,
            "mutably",
        ),
        (
            "immutable set retain",
            r#"
                use core::collections::HashSet;
                fn bad(s: HashSet<i32>) {
                    fn keep(_x: &i32) -> bool { true }
                    s.retain(keep);
                }
            "#,
            "mutably",
        ),
        (
            "mutation while keys iterator is live",
            r#"
                use core::collections::HashMap;
                fn bad(mut m: HashMap<i32, i32>) {
                    let mut it = m.keys();
                    m.clear();
                    let _ = it.next();
                }
            "#,
            "borrow",
        ),
        (
            "mutation while BinaryHeap::peek ref is live",
            r#"
                use core::collections::BinaryHeap;
                fn bad(mut h: BinaryHeap<i32>) {
                    let top = h.peek();
                    h.pop();
                    let _ = top;
                }
            "#,
            "borrow",
        ),
        (
            "escaping local BinaryHeap::peek",
            r#"
                use core::collections::BinaryHeap;
                fn bad() -> Option<&i32> {
                    let mut h: BinaryHeap<i32> = BinaryHeap::new();
                    h.push(1);
                    h.peek()
                }
            "#,
            "cannot be returned",
        ),
        (
            "escaping local BTreeMap::keys",
            r#"
                use core::collections::BTreeMap;
                fn bad() -> core::iter::Iter<&i32> {
                    let mut m: BTreeMap<i32, i32> = BTreeMap::new();
                    m.insert(1, 2);
                    m.keys()
                }
            "#,
            "cannot be returned",
        ),
        (
            "FnOnce closure rejected for retain (needs FnMut)",
            r#"
                use core::collections::HashSet;
                fn bad(mut s: HashSet<i32>) {
                    let token = "once".to_string();
                    fn consume_once(x: &i32) -> bool {
                        let _moved = token;
                        *x > 0
                    }
                    s.retain(consume_once);
                }
            "#,
            "FnMut",
        ),
    ];

    for (label, source, expected) in cases {
        let errors = diagnostics(source);
        assert!(
            errors
                .iter()
                .any(|e| e.to_lowercase().contains(&expected.to_lowercase())),
            "{label}: expected diagnostic containing `{expected}`, got {errors:?}"
        );
    }
}
