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
fn map_and_set_borrowed_lookups_and_map_indexing_accept_valid_programs() {
    let source = r#"
use core::cmp::{Eq, Ord, Ordering, PartialEq, PartialOrd};
use core::hash::{Hash, Hasher};

struct Point {
    x: i32,
    y: i32,
}

impl Point {
    fn sum(&self) -> i32 {
        self.x + self.y
    }

    fn shift(&mut self, dx: i32) {
        self.x = self.x + dx;
    }
}

struct Key {
    id: i32,
}

impl PartialEq for Key {
    fn eq(&self, other: &Key) -> bool {
        self.id == other.id
    }
}

impl Eq for Key {}

impl Hash for Key {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

impl PartialOrd for Key {
    fn partial_cmp(&self, other: &Key) -> Option<Ordering> {
        Some(self.id.cmp(&other.id))
    }
}

impl Ord for Key {
    fn cmp(&self, other: &Key) -> Ordering {
        self.id.cmp(&other.id)
    }
}

struct Holder {
    map: HashMap<string, i32>,
}

fn hash_get_generic<K: Eq + Hash, V>(m: &HashMap<K, V>, k: &K) -> Option<&V> {
    m.get(k)
}

fn hash_get_mut_generic<K: Eq + Hash, V>(m: &mut HashMap<K, V>, k: &K) -> Option<&mut V> {
    m.get_mut(k)
}

fn hash_index_generic<K: Eq + Hash, V: Copy>(m: &HashMap<K, V>, k: &K) -> V {
    m[k]
}

fn btree_get_generic<K: Ord, V>(m: &BTreeMap<K, V>, k: &K) -> Option<&V> {
    m.get(k)
}

fn btree_index_generic<K: Ord, V: Copy>(m: &BTreeMap<K, V>, k: &K) -> V {
    m[k]
}

fn set_get_generic<T: Eq + Hash>(s: &HashSet<T>, k: &T) -> Option<&T> {
    s.get(k)
}

fn btree_set_get_generic<T: Ord>(s: &BTreeSet<T>, k: &T) -> Option<&T> {
    s.get(k)
}

fn return_param_borrow(m: &HashMap<string, Point>) -> &Point {
    &m["origin"]
}

fn return_param_mut_borrow(m: &mut BTreeMap<i32, Point>, k: &i32) -> &mut Point {
    &mut m[k]
}

fn lookup_with_temp_key(m: &HashMap<string, i32>) -> Option<&i32> {
    let temp = string::from("k");
    m.get(&temp)
}

fn lookup_set_with_temp_key(s: &HashSet<string>) -> Option<&string> {
    let temp = string::from("k");
    s.get(&temp)
}

fn main() {
    let mut hm: HashMap<string, Point> = HashMap::new();
    hm.insert(string::from("a"), Point { x: 1, y: 2 });
    let owned_key = string::from("a");
    let r1: Option<&Point> = hm.get("a");
    let r2: Option<&Point> = hm.get(&owned_key);
    let kv: Option<(&string, &Point)> = hm.get_key_value("a");
    let _ = (r1, r2, kv);
    if let Some(p) = hm.get_mut("a") {
        p.shift(5);
    }
    let _s1: i32 = hm["a"].sum();
    hm["a"].shift(3);
    hm["a"].x = 10;
    let p_ref: &Point = &hm["a"];
    let _x: i32 = p_ref.x;
    let p_mut: &mut Point = &mut hm[&owned_key];
    p_mut.y = 20;
    hm.insert(string::from("b"), Point { x: 3, y: 4 });

    let mut bm: BTreeMap<i32, i32> = BTreeMap::new();
    let mut k = 1;
    bm.insert(1, 10);
    let _v: i32 = bm[&k];
    let r = &bm[&k];
    k = 2;
    let _copy_r: i32 = *r;
    bm[&1] = 20;
    bm[&1] = bm[&1] + 5;
    let _ = bm.get(&1);
    let _ = bm.get_key_value(&1);
    if let Some(slot) = bm.get_mut(&1) {
        *slot = *slot + 1;
    }
    bm.remove(&1);

    let mut hs: HashSet<string> = HashSet::new();
    hs.insert(string::from("x"));
    let _hs_ref: Option<&string> = hs.get("x");
    let _hs_ref2: Option<&string> = hs.get(&owned_key);
    hs.insert(string::from("y"));

    let mut bs: BTreeSet<Key> = BTreeSet::new();
    bs.insert(Key { id: 7 });
    let _bs_ref: Option<&Key> = bs.get(&Key { id: 7 });
    bs.remove(&Key { id: 7 });

    let mut nested: HashMap<string, HashMap<i32, i32>> = HashMap::new();
    let mut inner: HashMap<i32, i32> = HashMap::new();
    inner.insert(1, 42);
    nested.insert(string::from("top"), inner);
    let _n1: i32 = nested["top"][&1];
    let _n2: Option<&i32> = nested["top"].get(&1);
    nested["top"][&1] = 99;

    let mut holder = Holder { map: HashMap::new() };
    holder.map.insert(string::from("a"), 1);
    holder.map.insert(string::from("b"), 2);
    let a = &holder.map["a"];
    let b = &holder.map["b"];
    let _sum = *a + *b;

    let mut boxed = Box::new(HashMap::<string, i32>::new());
    boxed.insert(string::from("k"), 5);
    let _bv: i32 = boxed["k"];
    boxed["k"] = 8;

    let _ = hash_get_generic(&nested["top"], &1);
    let _ = hash_get_mut_generic(&mut nested["top"], &1);
    let _ = hash_index_generic(&nested["top"], &1);
    let _ = btree_get_generic(&bm, &1);
    let _ = btree_index_generic(&bm, &1);
    let _ = set_get_generic(&hs, &owned_key);
    let _ = btree_set_get_generic(&bs, &Key { id: 7 });
    let _ = return_param_borrow(&hm);
    let mut bm2: BTreeMap<i32, Point> = BTreeMap::new();
    let _ = return_param_mut_borrow(&mut bm2, &1);
    let _ = lookup_with_temp_key(&holder.map);
    let _ = lookup_set_with_temp_key(&hs);
}
"#;
    let errors = diagnostics(source);
    assert!(errors.is_empty(), "unexpected diagnostics: {errors:#?}");
}

#[test]
fn map_and_set_type_and_bound_errors_are_rejected() {
    let cases = [
        (
            "HashSet indexing rejected",
            "fn f(s: HashSet<i32>) { let _ = s[&1]; }",
            "index",
        ),
        (
            "BTreeSet indexing rejected",
            "fn f(s: BTreeSet<i32>) { let _ = s[&1]; }",
            "index",
        ),
        (
            "HashSet get_mut unavailable",
            "fn f(mut s: HashSet<i32>) { let _ = s.get_mut(&1); }",
            "get_mut",
        ),
        (
            "BTreeSet get_mut unavailable",
            "fn f(mut s: BTreeSet<i32>) { let _ = s.get_mut(&1); }",
            "get_mut",
        ),
        (
            "HashMap index requires Eq and Hash",
            "struct Raw { x: i32 } fn f(m: HashMap<Raw, i32>, k: &Raw) -> i32 { m[k] }",
            "Eq",
        ),
        (
            "BTreeMap index requires Ord",
            "struct Raw { x: i32 } fn f(m: BTreeMap<Raw, i32>, k: &Raw) -> i32 { m[k] }",
            "Ord",
        ),
        (
            "Generic HashMap index requires bounds",
            "fn f<K, V: Copy>(m: &HashMap<K, V>, k: &K) -> V { m[k] }",
            "Eq",
        ),
        (
            "Generic BTreeMap index requires Ord bound",
            "fn f<K, V: Copy>(m: &BTreeMap<K, V>, k: &K) -> V { m[k] }",
            "Ord",
        ),
        (
            "HashMap index requires reference key",
            "fn f(m: HashMap<i32, i32>) -> i32 { m[1] }",
            "&i32",
        ),
        (
            "HashMap string index rejects owned string key",
            "fn f(m: HashMap<string, i32>, k: string) -> i32 { m[k] }",
            "&str",
        ),
        (
            "BTreeMap index rejects mismatched reference key",
            "fn f(m: BTreeMap<i32, i32>) -> i32 { m[&true] }",
            "&i32",
        ),
        (
            "Non-Copy value move through map indexing rejected",
            "fn f(m: HashMap<i32, string>) -> string { m[&1] }",
            "Copy",
        ),
        (
            "Immutable map index assignment rejected",
            "fn f(m: HashMap<i32, i32>) { m[&1] = 2; }",
            "immutable",
        ),
        (
            "Immutable map mutable index borrow rejected",
            "fn f(m: HashMap<i32, i32>) { let _ = &mut m[&1]; }",
            "immutable",
        ),
        (
            "Immutable map get_mut rejected",
            "fn f(m: HashMap<i32, i32>) { let _ = m.get_mut(&1); }",
            "mutable",
        ),
    ];
    for (label, source, expected) in cases {
        let errors = diagnostics(source);
        assert!(
            !errors.is_empty(),
            "{label}: expected diagnostics, got none"
        );
        assert!(
            errors
                .iter()
                .any(|e| e.to_lowercase().contains(&expected.to_lowercase())),
            "{label}: expected diagnostic mentioning `{expected}`, got {errors:#?}"
        );
    }
}

#[test]
fn map_and_set_borrow_aliasing_and_escape_rules_are_enforced() {
    let cases = [
        (
            "cannot return local HashMap::get",
            "fn f() -> Option<&i32> { let mut m: HashMap<i32, i32> = HashMap::new(); m.insert(1, 2); m.get(&1) }",
            "return",
        ),
        (
            "cannot return local BTreeMap::get_mut",
            "fn f() -> Option<&mut i32> { let mut m: BTreeMap<i32, i32> = BTreeMap::new(); m.insert(1, 2); m.get_mut(&1) }",
            "return",
        ),
        (
            "cannot return local HashMap::get_key_value",
            "fn f() -> Option<(&i32, &i32)> { let mut m: HashMap<i32, i32> = HashMap::new(); m.insert(1, 2); m.get_key_value(&1) }",
            "return",
        ),
        (
            "cannot return local HashSet::get",
            "fn f() -> Option<&i32> { let mut s: HashSet<i32> = HashSet::new(); s.insert(1); s.get(&1) }",
            "return",
        ),
        (
            "cannot return local map index borrow",
            "fn f() -> &i32 { let mut m: HashMap<i32, i32> = HashMap::new(); m.insert(1, 2); &m[&1] }",
            "return",
        ),
        (
            "cannot return local map mut index borrow",
            "fn f() -> &mut i32 { let mut m: BTreeMap<i32, i32> = BTreeMap::new(); m.insert(1, 2); &mut m[&1] }",
            "return",
        ),
        (
            "cannot hold two concurrent mutable index borrows of same map",
            "fn f(mut m: HashMap<i32, i32>) { let a = &mut m[&1]; let b = &mut m[&2]; *a = 1; *b = 2; }",
            "borrow",
        ),
        (
            "cannot hold get_mut and shared index borrow simultaneously",
            "fn f(mut m: HashMap<i32, i32>) { let a = m.get_mut(&1); let b = &m[&2]; let _ = (a, b); }",
            "borrow",
        ),
        (
            "cannot insert into HashMap while get borrow is live",
            "fn f(mut m: HashMap<i32, i32>) { let r = m.get(&1); m.insert(2, 3); let _ = r; }",
            "borrow",
        ),
        (
            "cannot remove from BTreeMap while get_key_value borrow is live",
            "fn f(mut m: BTreeMap<i32, i32>) { let r = m.get_key_value(&1); m.remove(&1); let _ = r; }",
            "borrow",
        ),
        (
            "cannot clear HashMap while index borrow is live",
            "fn f(mut m: HashMap<i32, i32>) { let r = &m[&1]; m.clear(); let _ = *r; }",
            "borrow",
        ),
        (
            "cannot insert into HashSet while get borrow is live",
            "fn f(mut s: HashSet<i32>) { let r = s.get(&1); s.insert(2); let _ = r; }",
            "borrow",
        ),
        (
            "cannot remove from BTreeSet while get borrow is live",
            "fn f(mut s: BTreeSet<i32>) { let r = s.get(&1); s.remove(&1); let _ = r; }",
            "borrow",
        ),
        (
            "cannot move map while get borrow is live",
            "fn f(m: HashMap<i32, i32>) { let r = m.get(&1); let _moved = m; let _ = r; }",
            "referenced",
        ),
        (
            "cannot use moved key inside map index borrow",
            "fn f(m: HashMap<string, i32>, k: string) { let _moved = k; let _r = &m[&k]; }",
            "moved",
        ),
        (
            "cannot use moved key inside mutable map index borrow",
            "fn f(mut m: HashMap<string, i32>, k: string) { let _moved = k; let _r = &mut m[&k]; }",
            "moved",
        ),
    ];
    for (label, source, expected) in cases {
        let errors = diagnostics(source);
        assert!(
            !errors.is_empty(),
            "{label}: expected diagnostics, got none"
        );
        assert!(
            errors
                .iter()
                .any(|e| e.to_lowercase().contains(&expected.to_lowercase())),
            "{label}: expected diagnostic mentioning `{expected}`, got {errors:#?}"
        );
    }
}
