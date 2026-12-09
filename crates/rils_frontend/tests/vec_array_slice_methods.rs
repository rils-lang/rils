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
fn accepts_valid_vec_array_and_slice_helper_methods_and_traits() {
    let source = r#"
        use core::collections::{HashMap, HashSet};

        #[derive(Clone, PartialEq, Eq, Hash)]
        struct Tag {
            id: i32,
            items: Vec<string>,
        }

        fn inspect_slice(s: &[i32]) -> Option<&i32> {
            let mut cursor: &[i32] = s;
            let first = cursor.first();
            let last = cursor.last();
            let _ = (last, cursor.get(0usize));
            cursor = s;
            first
        }

        fn sum_slice(s: &[i32]) -> i32 {
            let mut total = 0;
            for x in s {
                total = total + *x;
            }
            total
        }

        fn bump_slice(s: &mut [i32]) {
            for x in s {
                *x = *x + 1;
            }
        }

        fn run() {
            let mut v = Vec::with_capacity(4usize);
            v.push(3);
            v.push(1);
            v.push(2);
            let _cap: usize = v.capacity();
            v.reserve(8usize);
            v.swap(0usize, 1usize);
            v.reverse();
            v.sort();
            fn cmp_desc(a: &i32, b: &i32) -> core::cmp::Ordering {
                b.cmp(a)
            }
            v.sort_by(cmp_desc);
            fn gt_one(x: &i32) -> bool {
                *x > 1
            }
            v.retain(gt_one);
            v.dedup();
            v.resize(4usize, 9);

            let cloned: Vec<i32> = v.clone();
            let mut map: HashMap<Vec<i32>, i32> = HashMap::new();
            map.insert(cloned, 1);
            let mut set: HashSet<Vec<i32>> = HashSet::new();
            set.insert(v.clone());

            let tag = Tag { id: 1, items: vec!["a".to_string()] };
            let tag2 = tag.clone();
            let mut tag_set: HashSet<Tag> = HashSet::new();
            tag_set.insert(tag);
            tag_set.insert(tag2);

            {
                let s: &[i32] = v.as_slice();
                let _ = inspect_slice(s);
                let _ = sum_slice(s);
                let _copied: Vec<i32> = s.to_vec();
            }
            {
                let ms: &mut [i32] = v.as_mut_slice();
                bump_slice(ms);
                if let Some(x) = ms.first_mut() {
                    *x = *x + 10;
                }
                if let Some(x) = ms.last_mut() {
                    *x = *x + 20;
                }
                if let Some(x) = ms.get_mut(0usize) {
                    *x = *x + 1;
                }
            }
            if let Some(x) = v.get_mut(0usize) {
                *x = *x + 1;
            }
            if let Some(x) = v.first_mut() {
                *x = *x + 1;
            }
            if let Some(x) = v.last_mut() {
                *x = *x + 1;
            }

            let mut arr: [i32; 3] = [10, 20, 30];
            let arr_vec: Vec<i32> = arr.to_vec();
            let _ = (arr.get(1usize), arr.first(), arr.last(), arr.as_slice(), arr_vec);
            if let Some(x) = arr.get_mut(0usize) {
                *x = 11;
            }
            if let Some(x) = arr.first_mut() {
                *x = 12;
            }
            if let Some(x) = arr.last_mut() {
                *x = 31;
            }
            bump_slice(arr.as_mut_slice());

            let words: Vec<string> = vec!["a".to_string(), "b".to_string()];
            let sep = ",".to_string();
            let _j1: string = words.join(", ");
            let _j2: string = words.join(&sep);
            let _j3: string = words.as_slice().join("-");

            let refs: Vec<&str> = vec!["x", "y"];
            let _j4: string = refs.join("/");
            let _j5: string = refs.as_slice().join(&sep);

            let arr_refs: [&str; 2] = ["p", "q"];
            let _j6: string = arr_refs.join(":");
            let arr_strs: [string; 2] = ["m".to_string(), "n".to_string()];
            let _j7: string = arr_strs.join(".");
        }
    "#;
    let errors = diagnostics(source);
    assert!(errors.is_empty(), "unexpected diagnostics: {errors:?}");
}

#[test]
fn rejects_missing_trait_bounds_and_unspecialized_join() {
    let cases = [
        (
            "Vec<NoClone>::clone",
            "struct NoClone { x: i32 } fn f(v: Vec<NoClone>) -> Vec<NoClone> { v.clone() }",
            "Clone",
        ),
        (
            "Vec<NoClone>::resize",
            "struct NoClone { x: i32 } fn f(mut v: Vec<NoClone>, x: NoClone) { v.resize(2usize, x); }",
            "Clone",
        ),
        (
            "Vec<NoOrd>::sort",
            "struct NoOrd { x: i32 } fn f(mut v: Vec<NoOrd>) { v.sort(); }",
            "Ord",
        ),
        (
            "Vec<NoPartialEq>::dedup",
            "struct NoEq { x: i32 } fn f(mut v: Vec<NoEq>) { v.dedup(); }",
            "PartialEq",
        ),
        (
            "Vec<NoHash> in HashSet",
            "use core::collections::HashSet; #[derive(PartialEq, Eq)] struct NoHash { x: i32 } fn f() { let mut s: HashSet<Vec<NoHash>> = HashSet::new(); s.insert(vec![NoHash { x: 1 }]); }",
            "Hash",
        ),
        (
            "Vec<NoEq> in HashMap",
            "use core::collections::HashMap; #[derive(PartialEq, Hash)] struct NoEq { x: i32 } fn f() { let mut m: HashMap<Vec<NoEq>, i32> = HashMap::new(); m.insert(vec![NoEq { x: 1 }], 1); }",
            "Eq",
        ),
        (
            "[NoClone; 2]::to_vec",
            "struct NoClone { x: i32 } fn f(a: [NoClone; 2]) -> Vec<NoClone> { a.to_vec() }",
            "Clone",
        ),
        (
            "&[NoClone]::to_vec",
            "struct NoClone { x: i32 } fn f(s: &[NoClone]) -> Vec<NoClone> { s.to_vec() }",
            "Clone",
        ),
    ];
    for (label, source, expected) in cases {
        let errors = diagnostics(source);
        assert!(
            errors.iter().any(|m| m.contains(expected)),
            "{label}: expected diagnostic containing `{expected}`, got {errors:?}"
        );
    }

    for (label, source) in [
        (
            "Vec<i32>::join",
            "fn f(v: Vec<i32>) { let _ = v.join(\",\"); }",
        ),
        (
            "[i32; 2]::join",
            "fn f(a: [i32; 2]) { let _ = a.join(\",\"); }",
        ),
        ("&[i32]::join", "fn f(s: &[i32]) { let _ = s.join(\",\"); }"),
    ] {
        let errors = diagnostics(source);
        assert!(
            !errors.is_empty(),
            "{label}: expected diagnostic on non-string join receiver"
        );
    }
}

#[test]
fn enforces_borrow_escape_mutability_aliasing_and_fn_mut_rules() {
    let cases = [
        (
            "Vec::as_slice escaping local",
            "fn bad() -> &[i32] { let v = vec![1, 2]; v.as_slice() }",
        ),
        (
            "Vec::get escaping local",
            "fn bad() -> Option<&i32> { let v = vec![1, 2]; v.get(0usize) }",
        ),
        (
            "Array::as_slice escaping local",
            "fn bad() -> &[i32] { let a: [i32; 2] = [1, 2]; a.as_slice() }",
        ),
        (
            "temporary Vec::get stored in binding",
            "fn bad() { let r = vec![1, 2].get(0usize); let _ = r; }",
        ),
        (
            "temporary array as_slice stored in binding",
            "fn bad() { let s = [1, 2].as_slice(); let _ = s; }",
        ),
        (
            "mutating Vec while as_slice is live",
            "fn bad() { let mut v = vec![1, 2]; let s = v.as_slice(); v.push(3); let _ = s; }",
        ),
        (
            "swapping Vec while get borrow is live",
            "fn bad() { let mut v = vec![1, 2]; let r = v.get(0usize); v.swap(0usize, 1usize); let _ = r; }",
        ),
        (
            "reserving Vec while first borrow is live",
            "fn bad() { let mut v = vec![1, 2]; let r = v.first(); v.reserve(4usize); let _ = r; }",
        ),
        (
            "mutating Vec while iterating its slice",
            "fn bad() { let mut v = vec![1, 2]; for x in v.as_slice() { v.push(*x); } }",
        ),
        (
            "get_mut on immutable Vec",
            "fn bad() { let v = vec![1, 2]; let _ = v.get_mut(0usize); }",
        ),
        (
            "get_mut on shared slice",
            "fn bad(s: &[i32]) { let _ = s.get_mut(0usize); }",
        ),
        (
            "as_mut_slice on immutable array",
            "fn bad() { let a: [i32; 2] = [1, 2]; let _ = a.as_mut_slice(); }",
        ),
        (
            "FnOnce closure rejected by retain (requires FnMut)",
            r#"
                fn bad() {
                    let mut v = vec![1, 2];
                    let owned = "once".to_string();
                    fn pred(x: &i32) -> bool {
                        let _consumed = owned;
                        *x > 0
                    }
                    v.retain(pred);
                }
            "#,
        ),
        (
            "FnOnce closure rejected by sort_by (requires FnMut)",
            r#"
                fn bad() {
                    let mut v = vec![2, 1];
                    let owned = "once".to_string();
                    fn cmp(a: &i32, b: &i32) -> core::cmp::Ordering {
                        let _consumed = owned;
                        a.cmp(b)
                    }
                    v.sort_by(cmp);
                }
            "#,
        ),
    ];
    for (label, source) in cases {
        let errors = diagnostics(source);
        assert!(
            !errors.is_empty(),
            "{label}: expected ownership/mutability/FnMut diagnostic, got none"
        );
    }
}
