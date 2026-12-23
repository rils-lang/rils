use rils_bytecode::{BYTECODE_FORMAT_VERSION, BytecodeModule, compile};

fn assert_all_backends_true(label: &str, source: &str) {
    let interpreted = rils_runtime::eval_value(source)
        .unwrap_or_else(|error| panic!("{label} interpreter failed: {error}"));
    let compiled =
        compile(source).unwrap_or_else(|error| panic!("{label} compiler failed: {error}"));
    let bytes = compiled
        .to_bytes()
        .unwrap_or_else(|error| panic!("{label} encode failed: {error}"));
    assert_eq!(
        BYTECODE_FORMAT_VERSION, 9,
        "{label}: .rilsbc format version must remain v9"
    );
    let loaded = BytecodeModule::from_bytes(&bytes)
        .unwrap_or_else(|error| panic!("{label} decode failed: {error}"));
    for (backend, value) in [
        ("interpreter", interpreted),
        (
            "vm",
            compiled
                .execute_value()
                .unwrap_or_else(|error| panic!("{label} vm failed: {error}")),
        ),
        (
            "loaded vm",
            loaded
                .execute_value()
                .unwrap_or_else(|error| panic!("{label} loaded vm failed: {error}")),
        ),
    ] {
        assert_eq!(
            value.get_cloned::<bool>(),
            Ok(true),
            "{label} ({backend}) returned {value:?}"
        );
    }
}

#[test]
fn map_set_borrowed_lookup_and_index_agree_across_interpreter_vm_and_reloaded_bytecode() {
    for (label, source) in [
        (
            "borrowed_lookups",
            include_str!("fixtures/map_set_borrowed_lookup_and_index/borrowed_lookups.rils"),
        ),
        (
            "map_indexing_places",
            include_str!("fixtures/map_set_borrowed_lookup_and_index/map_indexing_places.rils"),
        ),
        (
            "custom_key_callbacks",
            include_str!("fixtures/map_set_borrowed_lookup_and_index/custom_key_callbacks.rils"),
        ),
    ] {
        assert_all_backends_true(label, source);
    }
}

#[test]
fn missing_map_index_keys_return_consistent_runtime_errors_across_backends() {
    let cases = [
        (
            "HashMap i32 read missing",
            "let mut m: HashMap<i32, i32> = HashMap::new(); m.insert(1, 10); let _ = m[&2]; true",
        ),
        (
            "HashMap string read missing",
            r#"let mut m: HashMap<string, i32> = HashMap::new(); m.insert(string::from("a"), 1); let _ = m["missing"]; true"#,
        ),
        (
            "HashMap assign missing does not insert",
            r#"let mut m: HashMap<string, i32> = HashMap::new(); m["missing"] = 1; true"#,
        ),
        (
            "HashMap shared borrow missing",
            "let m: HashMap<i32, i32> = HashMap::new(); let _ = &m[&1]; true",
        ),
        (
            "HashMap mut borrow missing",
            "let mut m: HashMap<i32, i32> = HashMap::new(); let _ = &mut m[&1]; true",
        ),
        (
            "BTreeMap i32 read missing",
            "let mut m: BTreeMap<i32, i32> = BTreeMap::new(); m.insert(1, 10); let _ = m[&2]; true",
        ),
        (
            "BTreeMap string assign missing",
            r#"let mut m: BTreeMap<string, i32> = BTreeMap::new(); m["missing"] = 9; true"#,
        ),
        (
            "BTreeMap custom Ord key missing",
            r#"
use core::cmp::{Eq, Ord, Ordering, PartialEq, PartialOrd};
struct K { v: i32 }
impl PartialEq for K { fn eq(&self, other: &K) -> bool { self.v == other.v } }
impl Eq for K {}
impl PartialOrd for K { fn partial_cmp(&self, other: &K) -> Option<Ordering> { Some(self.v.cmp(&other.v)) } }
impl Ord for K { fn cmp(&self, other: &K) -> Ordering { self.v.cmp(&other.v) } }
let mut m: BTreeMap<K, i32> = BTreeMap::new();
m.insert(K { v: 1 }, 10);
let _ = m[&K { v: 2 }];
true
"#,
        ),
        (
            "Nested map missing outer key",
            r#"let m: HashMap<string, HashMap<i32, i32>> = HashMap::new(); let _ = m["a"][&1]; true"#,
        ),
        (
            "Nested map missing inner key",
            r#"let mut m: HashMap<string, HashMap<i32, i32>> = HashMap::new(); m.insert(string::from("a"), HashMap::new()); let _ = m["a"][&1]; true"#,
        ),
    ];

    for (label, source) in cases {
        let interp_err = rils_runtime::eval_value(source)
            .expect_err(&format!("{label}: interpreter must fail"))
            .to_string();
        let compiled = compile(source).unwrap();
        let bytes = compiled.to_bytes().unwrap();
        let loaded = BytecodeModule::from_bytes(&bytes).unwrap();
        let vm_err = compiled
            .execute_value()
            .expect_err(&format!("{label}: vm must fail"))
            .to_string();
        let loaded_err = loaded
            .execute_value()
            .expect_err(&format!("{label}: loaded vm must fail"))
            .to_string();
        for (backend, err) in [
            ("interpreter", &interp_err),
            ("vm", &vm_err),
            ("loaded vm", &loaded_err),
        ] {
            assert!(
                err.contains("no entry found for key"),
                "{label} ({backend}): expected `no entry found for key`, got: {err}"
            );
        }
    }
}
