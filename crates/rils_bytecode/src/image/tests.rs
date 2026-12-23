use super::*;
use crate::FloatType;
mod aggregate;
#[path = "../../tests/unit/conditional_copy.rs"]
mod conditional_copy;
mod construction;
mod copy;
#[path = "../../tests/unit/module_bindings.rs"]
mod module_bindings;
#[path = "../../tests/unit/record_patterns.rs"]
mod record_patterns;
mod returns;
#[path = "../../tests/unit/scalar_frames.rs"]
mod scalar_frames;

#[path = "../../tests/unit/mixed_frames.rs"]
mod mixed_frames;
#[path = "../../tests/unit/shared_reference_permissions.rs"]
mod shared_reference_permissions;
mod storage;
#[path = "../../tests/unit/unused_unit.rs"]
mod unused_unit;

fn assert_matches_interpreter(source: &str) {
    let interpreted = crate::eval(source).expect("source should interpret");
    let module = compile(source).expect("source should compile");
    let compiled = module.execute_value().expect("bytecode should execute");
    assert_eq!(compiled, interpreted);
}

#[test]
fn emits_and_round_trips_typed_integer_binary_instructions() {
    let module = compile("let mut value: i32 = 0; while value < 3 { value = value + 1; } value")
        .expect("source should compile");

    let has_i32_binary = |module: &BytecodeModule| {
        module
            .functions
            .iter()
            .flat_map(|function| &function.instructions)
            .any(|instruction| {
                matches!(
                    instruction.instruction,
                    Instruction::IntegerBinary {
                        integer: IntegerType::I32,
                        ..
                    }
                )
            })
    };
    assert!(has_i32_binary(&module));
    assert_eq!(
        module.execute_value().unwrap(),
        Value::from(rils_execution::value::native_i32(3))
    );

    let image = module.to_bytes().expect("module serializes");
    let loaded = BytecodeModule::from_bytes(&image).expect("module deserializes");
    assert!(has_i32_binary(&loaded));
    assert_eq!(
        loaded.execute_value().unwrap(),
        Value::from(rils_execution::value::native_i32(3))
    );
}

#[test]
fn reference_containers_match_the_interpreter() {
    assert_matches_interpreter(
        r#"
        fn identity(value: &i32) -> Option<&i32> {
            Some(value)
        }

        fn run(flag: bool) -> i32 {
            let source = 41;
            let wrapped = if flag { identity(&source) } else { Some(&source) };
            let values = [wrapped];
            *values[0].unwrap()
        }

        run(true) + run(false)
        "#,
    );
}

#[test]
fn trait_metadata_constructs_and_calls_persistent_default_instances() {
    let module = compile(
        r#"
            trait Behaviour: Default {
                fn tick(&mut self, amount: i32) -> i32;
            }

            #[derive(Default)]
            struct State { value: i32 }

            impl Behaviour for State {
                fn tick(&mut self, amount: i32) -> i32 {
                    self.value = self.value + amount;
                    self.value
                }
            }
        "#,
    )
    .expect("behaviour should compile");

    let implementations = module
        .trait_implementations("Behaviour")
        .collect::<Vec<_>>();
    assert_eq!(implementations.len(), 1);
    assert_eq!(implementations[0].target(), "State");
    assert_eq!(implementations[0].source(), SourceId::UNKNOWN);

    let host = BytecodeHost::standard();
    let mut state = module
        .construct_default_value_with_host_and_limit("State", &host, 1_000_000)
        .expect("Default should construct the state");
    let first = module
        .call_trait_method_value_with_host_and_limit(
            "State",
            "Behaviour",
            "tick",
            &mut state,
            vec![Value::from(rils_execution::value::native_i32(2))],
            &host,
            1_000_000,
        )
        .expect("first trait call should succeed");
    let second = module
        .call_trait_method_value_with_host_and_limit(
            "State",
            "Behaviour",
            "tick",
            &mut state,
            vec![Value::from(rils_execution::value::native_i32(3))],
            &host,
            1_000_000,
        )
        .expect("second trait call should preserve state");
    assert_eq!(first, Value::from(rils_execution::value::native_i32(2)));
    assert_eq!(second, Value::from(rils_execution::value::native_i32(5)));

    let decoded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    assert_eq!(
        decoded
            .trait_implementations("Behaviour")
            .next()
            .map(BytecodeTraitImplementation::target),
        Some("State")
    );
}

#[test]
fn project_trait_metadata_preserves_each_implementation_source() {
    let directory = std::env::temp_dir().join(format!(
        "rils-bytecode-trait-source-test-{}",
        std::process::id()
    ));
    let scripts = directory.join("scripts");
    std::fs::create_dir_all(&scripts).unwrap();
    std::fs::write(
        directory.join("rils.toml"),
        "[project]\nname = \"trait_sources\"\nsrc = \"scripts\"\n",
    )
    .unwrap();
    let behaviour_source = |name: &str| {
        format!(
            "trait Behaviour: Default {{ fn tick(&mut self); }}\n\
             #[derive(Default)] struct {name};\n\
             impl Behaviour for {name} {{ fn tick(&mut self) {{ }} }}\n"
        )
    };
    let first = scripts.join("first.rils");
    let second = scripts.join("second.rils");
    std::fs::write(
        &first,
        format!("mod second;\n{}", behaviour_source("First")),
    )
    .unwrap();
    std::fs::write(&second, behaviour_source("Second")).unwrap();

    let module = crate::compile_file(&first).expect("project should compile");
    let mut sources = module
        .trait_implementations("Behaviour")
        .map(|implementation| {
            module
                .source_name(implementation.source())
                .expect("file implementation should retain its source")
                .replace('\\', "/")
        })
        .collect::<Vec<_>>();
    sources.sort();
    assert_eq!(sources.len(), 2);
    assert!(sources[0].ends_with("/scripts/first.rils"));
    assert!(sources[1].ends_with("/scripts/second.rils"));

    std::fs::remove_file(first).unwrap();
    std::fs::remove_file(second).unwrap();
    std::fs::remove_file(directory.join("rils.toml")).unwrap();
    std::fs::remove_dir(scripts).unwrap();
    std::fs::remove_dir(directory).unwrap();
}

#[test]
fn compiles_arithmetic_blocks_and_short_circuiting() {
    assert_matches_interpreter(
        r#"
                let mut value = 2;
                let selected = if true && (value < 4) {
                    value = value * 5;
                    value + 1
                } else {
                    0
                };
                selected
            "#,
    );
    assert_matches_interpreter(r#"let text = "ri".to_string() + "ls"; text"#);
}

#[test]
fn integer_intrinsic_expansion_matches_interpreter() {
    assert_matches_interpreter(
        r#"
            let min = -127i8 - 1i8;
            assert!(min.checked_abs().is_none());
            assert!(min.saturating_abs() == 127i8);
            let absolute = min.overflowing_abs();
            assert!(absolute.0 == min && absolute.1);
            assert!(15u8.count_ones() == 4u32);
            assert!(1u8.leading_zeros() == 7u32);
            assert!(8u8.trailing_zeros() == 3u32);
            assert!(129u8.rotate_left(1u32) == 3u8);
            assert!(1u8.checked_shl(8u32).is_none());
            assert!(1u8.wrapping_shl(9u32) == 2u8);
            let shifted = 1u8.overflowing_shl(8u32);
            assert!(shifted.0 == 1u8 && shifted.1);
            assert!(1u16.swap_bytes() == 256u16);
            assert!(1u8.reverse_bits() == 128u8);
            assert!(3i32.pow(4u32) == 81);
            assert!(20i8.checked_pow(2u32).is_none());
            assert!(20i8.saturating_pow(2u32) == 127i8);
            assert!((-5i32).div_euclid(2) == -3);
            (-5i32).rem_euclid(2)
        "#,
    );
}

#[test]
fn integer_associated_constants_match_interpreter() {
    assert_matches_interpreter(
        r#"
            assert!(i8::MIN == -127i8 - 1i8);
            assert!(u8::MAX == 255u8);
            assert!(i128::BITS == 128u32);
            assert!(usize::BITS == isize::BITS);
            i64::MAX
        "#,
    );
}

#[test]
fn float_intrinsics_match_interpreter() {
    assert_matches_interpreter(
        r#"
            assert!((-3.5f64).abs() == 3.5f64);
            assert!((-3.5f64).floor() == -4f64);
            assert!(4f64.sqrt() == 2f64);
            assert!(5f64.clamp(0f64, 4f64) == 4f64);
            assert!((-1f64).sqrt().is_nan());
            assert!(f32::NAN.is_nan());
            assert!(f64::INFINITY.is_infinite());
            2f32.mul_add(3f32, 4f32)
        "#,
    );
}

#[test]
fn core_string_and_vec_helpers_match_interpreter() {
    assert_matches_interpreter(
        r#"
            let text = "  alpha beta alpha  ";
            let trimmed = text.trim();
            assert!(text.len() == 20usize);
            assert!(!text.is_empty());
            assert!(text.contains("beta"));
            assert!(text.starts_with("  alpha"));
            assert!(text.ends_with("alpha  "));
            assert!(text.find("beta").unwrap() == 8usize);
            assert!(("missing".find("x")).is_none());
            assert!(trimmed.replace("alpha", "rils") == "rils beta rils");
            assert!(trimmed == "alpha beta alpha");

            let empty: [i32; 0] = [];
            assert!(empty.is_empty());
            let mut values = Vec::from([1, 2, 3, 4]);
            values.truncate(2usize);
            assert!(values.len() == 2usize);
            values.clear();
            values.is_empty()
        "#,
    );
}

#[test]
fn string_and_iterator_expansion_matches_interpreter() {
    assert_matches_interpreter(
        r#"
            assert!("Straße".to_uppercase() == "STRASSE");
            assert!("éaé".rfind("é").unwrap() == 3usize);
            assert!("R世".chars().count() == 2usize);
            assert!("R世".bytes().count() == 4usize);
            let mut values = "a,b,c".split(",").skip(1usize).collect_vec();
            assert!(values.remove(0usize) == "b");
            assert!(values.remove(0usize) == "c");
            let mut count = 0usize;
            for character in "Rils".chars() {
                count = count + 1usize;
            }
            count
        "#,
    );
}

#[test]
fn collection_search_and_owned_mutation_match_interpreter() {
    assert_matches_interpreter(
        r#"
            let values = [1, 2, 3];
            let two = 2;
            let seven = 7;
            assert!(values.contains(&two));
            assert!(!values.contains(&seven));
            assert!("alpha".contains("ph"));

            let mut first = Vec::from([1, 3, 4]);
            first.insert(1usize, 2);
            assert!(first.remove(3usize) == 4);
            first.push(5);
            assert!(first.swap_remove(0usize) == 1);
            let second = Vec::from([6, 7]);
            first.extend(second);
            assert!(first.len() == 5usize);
            assert!(first.contains(&seven));
            first[0usize] + first[4usize]
        "#,
    );
}

#[test]
fn option_and_result_helpers_match_interpreter() {
    assert_matches_interpreter(
        r#"
            let mut option = Some(40);
            let taken = option.take();
            assert!((option).is_none());
            assert!(taken.expect("expected a value") == 40);

            let ok: Result<i32, string> = Ok(2);
            let err: Result<i32, string> = Err("failed".to_string());
            assert!(ok.ok().expect("expected Ok") == 2);
            assert!(err.err().expect("expected Err") == "failed");
            true
        "#,
    );
}

#[test]
fn option_state_operations_match_interpreter() {
    assert_matches_interpreter(
        r#"
            let left = Some(2);
            let missing: Option<i32> = None;
            assert!(left.or(Some(7)).unwrap() == 2);
            assert!(missing.or(Some(7)).unwrap() == 7);
            assert!(Some(3).xor(None).unwrap() == 3);
            assert!(None.xor(Some(4)).unwrap() == 4);
            assert!(Some(3).xor(Some(4)).is_none());

            let mut value = Some(10);
            assert!(value.replace(20).unwrap() == 10);
            assert!(value.unwrap() == 20);
            let mut empty: Option<i32> = None;
            assert!(empty.replace(30).is_none());
            empty.unwrap()
        "#,
    );
}

#[test]
fn established_option_and_result_methods_match_interpreter() {
    assert_matches_interpreter(
        r#"
            let present = Some(40);
            assert!(present.is_some());
            let missing: Option<i32> = None;
            assert!(missing.is_none());
            assert!(missing.unwrap_or(2) == 2);

            let ok: Result<i32, string> = Ok(42);
            assert!(ok.is_ok());
            assert!(ok.unwrap() == 42);
            let err: Result<i32, string> = Err("failed".to_string());
            assert!(err.is_err());
            err.unwrap_or(7)
        "#,
    );
}

#[test]
fn result_error_extraction_matches_interpreter() {
    assert_matches_interpreter(
        r#"
            let first: Result<i32, string> = Err("missing".to_string());
            assert!(first.unwrap_err() == "missing");
            let second: Result<i32, string> = Err("invalid".to_string());
            second.expect_err("expected failure")
        "#,
    );
}

#[test]
fn option_result_combinators_match_interpreter() {
    assert_matches_interpreter(
        r#"
            fn double(value: i32) -> i32 { value * 2 }
            fn maybe(value: i32) -> Option<i32> {
                if value > 0 { Some(value + 1) } else { None }
            }
            fn fallback() -> Option<i32> { Some(9) }
            assert!(Some(20).map(double).unwrap() == 40);
            assert!(Some(4).and_then(maybe).unwrap() == 5);
            let missing: Option<i32> = None;
            assert!(missing.or_else(fallback).unwrap() == 9);

            fn ok_double(value: i32) -> Result<i32, string> { Ok(value * 2) }
            fn error_len(value: string) -> usize { value.len() }
            fn recover(value: string) -> Result<i32, usize> { Err(value.len()) }
            let ok: Result<i32, string> = Ok(10);
            assert!(ok.map(double).unwrap() == 20);
            let failed: Result<i32, string> = Err("bad".to_string());
            assert!(failed.map_err(error_len).unwrap_err() == 3usize);
            let chained: Result<i32, string> = Ok(11);
            assert!(chained.and_then(ok_double).unwrap() == 22);
            let recovered: Result<i32, string> = Err("oops".to_string());
            recovered.or_else(recover).unwrap_err()
        "#,
    );
}

#[test]
fn option_result_callbacks_compile_to_native_imports() {
    let source = include_str!("../../tests/fixtures/native_callbacks.rils");
    let module = compile(source).unwrap();
    let symbols = module
        .native_imports
        .iter()
        .map(|import| import.symbol.as_str())
        .filter(|symbol| {
            symbol.starts_with("core::option::") || symbol.starts_with("core::result::")
        })
        .collect::<HashSet<_>>();
    assert_eq!(
        symbols,
        HashSet::from([
            "core::option::option::map",
            "core::option::option::and_then",
            "core::option::option::or_else",
            "core::option::option::filter",
            "core::option::option::is_none",
            "core::option::option::unwrap",
            "core::result::result::map",
            "core::result::result::map_err",
            "core::result::result::and_then",
            "core::result::result::or_else",
            "core::result::result::unwrap",
            "core::result::result::unwrap_err",
        ])
    );
    assert!(
        module
            .functions
            .iter()
            .flat_map(|function| &function.instructions)
            .any(|instruction| matches!(instruction.instruction, Instruction::CallNative { .. }))
    );
}

#[test]
fn option_result_combinators_skip_unselected_callbacks() {
    assert_matches_interpreter(
        r#"
            fn fail_value(value: i32) -> i32 {
                let missing: Option<i32> = None;
                missing.unwrap()
            }
            fn fail_option() -> Option<i32> {
                let missing: Option<i32> = None;
                missing.unwrap();
                None
            }
            fn fail_error(value: string) -> usize {
                let missing: Option<usize> = None;
                missing.unwrap()
            }
            let none: Option<i32> = None;
            assert!(none.map(fail_value).is_none());
            assert!(Some(7).or_else(fail_option).unwrap() == 7);
            let ok: Result<i32, string> = Ok(21);
            ok.map_err(fail_error).unwrap()
        "#,
    );
}

#[test]
fn compiles_while_break_and_continue() {
    assert_matches_interpreter(
        r#"
                let mut current = 0;
                let mut total = 0;
                while current < 8 {
                    current = current + 1;
                    if current % 2 == 0 { continue; }
                    if current > 5 { break; }
                    total = total + current;
                }
                total
            "#,
    );
}

#[test]
fn compiles_loop_values_and_moves() {
    assert_matches_interpreter(
        r#"
                let value = { loop { break 42; } };
                value
            "#,
    );
    assert_matches_interpreter(r#"let text = "owned".to_string(); let moved = text; moved"#);
}

#[test]
fn compiled_modules_are_reusable_and_limit_steps() {
    let module = compile("let value = 40; value + 2").unwrap();
    assert_eq!(
        module.execute_value().unwrap(),
        Value::from(rils_execution::value::native_i32(42))
    );
    assert_eq!(
        module.execute_value().unwrap(),
        Value::from(rils_execution::value::native_i32(42))
    );
    assert!(module.instruction_count() > 0);
    assert!(module.register_count() > 0);

    let endless = compile("loop {}").unwrap();
    let error = endless.execute_value_with_limit(16).unwrap_err();
    assert!(error.message.contains("step limit"));

    let recursion = compile(
        r#"
                fn recurse(value: i32) -> i32 { recurse(value + 1) }
                recurse(0)
            "#,
    )
    .unwrap();
    let error = recursion.execute_value_with_limit(10_000).unwrap_err();
    assert!(error.message.contains("call stack"));
}

#[test]
fn calls_named_functions_with_arguments() {
    let module = compile("pub fn add(left: i32, right: i32) -> i32 { left + right }").unwrap();
    assert_eq!(
        module
            .call_value(
                "add",
                vec![
                    Value::from(rils_execution::value::native_i32(20)),
                    Value::from(rils_execution::value::native_i32(22))
                ]
            )
            .unwrap(),
        Value::from(rils_execution::value::native_i32(42))
    );

    let error = module.call_value("missing", Vec::new()).unwrap_err();
    assert!(error.message.contains("unknown exported function"));
    let error = module
        .call_value(
            "add",
            vec![Value::from(rils_execution::value::native_i32(1))],
        )
        .unwrap_err();
    assert!(error.message.contains("expects 2 arguments"));

    let private = compile("fn hidden() -> i32 { 42 }").unwrap();
    let error = private.call_value("hidden", Vec::new()).unwrap_err();
    assert!(error.message.contains("unknown exported function"));
}

#[test]
fn rejects_direct_construction_of_private_box_storage() {
    let error = compile(
        r#"
            struct Node { value: i32, next: Option<Box<Node>> }
            pub fn main() -> usize {
                let tail: Node = Node { value: 42, next: None };
                let head: Node = Node { value: 1, next: Some(Box { value: tail }) };
                let boxed = head.next.unwrap();
                let node = boxed.value;
                node.value
            }
        "#,
    )
    .err()
    .expect("Box has private storage");
    assert!(
        error
            .to_string()
            .contains("cannot construct opaque type `Box`")
    );
}

#[test]
fn constructs_and_clones_rc_handles_with_explicit_type_arguments() {
    let module = compile(
        r#"
            pub fn main() -> usize {
                let value: i32 = 7;
                let handle: Rc<i32> = Rc::<i32>::new(value);
                let clone = handle.clone();
                clone.strong_count()
            }
        "#,
    )
    .expect("Rc source should compile");
    let strong_count = module.call_value("main", Vec::new()).unwrap();
    assert!(
        strong_count
            .get_cloned::<usize>()
            .ok()
            .is_some_and(|count| count >= 2)
    );
}

#[test]
fn upgrades_weak_handles_while_the_rc_is_alive() {
    let module = compile(
        r#"
            pub fn main() -> usize {
                let handle: Rc<i32> = Rc::new(7);
                let weak = handle.downgrade();
                weak.upgrade().unwrap().strong_count()
            }
        "#,
    )
    .expect("Weak source should compile");
    assert!(
        module
            .call_value("main", Vec::new())
            .unwrap()
            .get_cloned::<usize>()
            .ok()
            .is_some_and(|count| count >= 1)
    );
}

#[test]
fn mutates_cell_values_in_bytecode() {
    let module = compile(
        r#"
            pub fn main() -> i32 {
                let cell: Cell<i32> = Cell::new(1);
                cell.set(2);
                cell.replace(3) + cell.get()
            }
        "#,
    )
    .expect("Cell source should compile");
    assert_eq!(
        module.call_value("main", Vec::new()).unwrap(),
        Value::from(rils_execution::value::native_i32(5))
    );
}

#[test]
fn borrows_ref_cell_values_in_bytecode() {
    let module = compile(
        r#"
            pub fn main() -> i32 {
                let cell: RefCell<i32> = RefCell::new(4);
                *cell.borrow() + cell.replace(5)
            }
        "#,
    )
    .expect("RefCell source should compile");
    assert_eq!(
        module.call_value("main", Vec::new()).unwrap(),
        Value::from(rils_execution::value::native_i32(8))
    );
}

#[test]
fn executes_vec_deque_operations_in_bytecode() {
    let module = compile(
        r#"
            pub fn main() -> i32 {
                let mut queue: VecDeque<i32> = VecDeque::new();
                queue.push_back(2);
                queue.push_front(1);
                queue.pop_front().unwrap() + queue.pop_back().unwrap()
            }
        "#,
    )
    .expect("VecDeque source should compile");
    assert_eq!(
        module.call_value("main", Vec::new()).unwrap(),
        Value::from(rils_execution::value::native_i32(3))
    );
}

#[test]
fn executes_binary_heap_max_order_in_bytecode() {
    let source = r#"
        let mut heap: BinaryHeap<i32> = BinaryHeap::new();
        heap.push(2);
        heap.push(5);
        heap.push(1);
        heap.peek_cloned().unwrap() + heap.pop().unwrap()
            + heap.pop().unwrap() + heap.pop().unwrap()
    "#;
    assert_matches_interpreter(source);
    let module = compile(source).expect("BinaryHeap source should compile");
    assert_eq!(
        module.execute_value().unwrap(),
        Value::from(rils_execution::value::native_i32(13))
    );
}

#[test]
fn executes_btree_map_in_key_order_in_bytecode() {
    let source = r#"
        let mut map: BTreeMap<i32, i32> = BTreeMap::new();
        map.insert(3, 30);
        map.insert(1, 10);
        map.insert(2, 20);
        let first = map.first_key_cloned().unwrap();
        let last = map.last_key_cloned().unwrap();
        let mut order = 0;
        for entry in map {
            order = order * 10 + entry.0;
        }
        order + first + last
    "#;
    assert_matches_interpreter(source);
    assert_eq!(
        compile(source).unwrap().execute_value().unwrap(),
        Value::from(rils_execution::value::native_i32(127))
    );
}

#[test]
fn executes_btree_set_in_order_in_bytecode() {
    let source = r#"
        let mut left: BTreeSet<i32> = BTreeSet::new();
        let mut right: BTreeSet<i32> = BTreeSet::new();
        left.insert(3);
        left.insert(1);
        left.insert(2);
        right.insert(2);
        right.insert(4);
        let combined = left.union(&right);
        let mut order = 0;
        for value in combined {
            order = order * 10 + value;
        }
        order
    "#;
    assert_matches_interpreter(source);
    assert_eq!(
        compile(source).unwrap().execute_value().unwrap(),
        Value::from(rils_execution::value::native_i32(1234))
    );
}

#[test]
fn compiles_functions_recursion_and_early_return() {
    let source = r#"
            fn factorial(n: i32) -> i32 {
                if n <= 1 { return 1; }
                n * factorial(n - 1)
            }

            fn choose(flag: bool, value: i32) -> i32 {
                if flag { return value; }
                0
            }

            factorial(6) + choose(true, 2)
        "#;
    assert_matches_interpreter(source);
    let module = compile(source).unwrap();
    assert_eq!(module.function_count(), 2);
    assert_eq!(
        module.execute_value().unwrap(),
        Value::from(rils_execution::value::native_i32(722))
    );
}

#[test]
fn recursion_uses_explicit_vm_frames_and_respects_the_configured_limit() {
    let source = r#"
        fn countdown(n: i32) -> i32 {
            if n == 0 { 0 } else { countdown(n - 1) }
        }
        countdown(1000)
    "#;
    let module = compile(source).unwrap();
    assert_eq!(
        module.execute_value().unwrap(),
        Value::from(rils_execution::value::native_i32(0))
    );

    let error = module
        .execute_value_with_limits(crate::ExecutionLimits::new(1_000_000, 8))
        .unwrap_err();
    assert!(
        error
            .message
            .contains("call stack exceeded the 8 frame limit")
    );
}

#[test]
fn compiles_top_level_function_values_and_indirect_calls() {
    assert_matches_interpreter(
        r#"
                fn apply(transform: fn(i32) -> i32, value: i32) -> i32 {
                    transform(value)
                }

                fn double(value: i32) -> i32 { value * 2 }

                let transform = double;
                apply(transform, 21)
            "#,
    );
    assert_matches_interpreter(
        r#"
                fn answer() -> i32 { 42 }
                fn select() -> fn() -> i32 { answer }
                let selected = select();
                selected()
            "#,
    );
    assert_matches_interpreter(
        r#"
                fn answer() -> i32 { 42 }
                fn select() -> fn() -> i32 { answer }
                select()()
            "#,
    );
    assert_matches_interpreter(
        r#"
                fn left() -> i32 { 20 }
                fn right() -> i32 { 22 }
                (if true { left } else { right })() + right()
            "#,
    );
}

#[test]
fn compiles_bound_methods_and_general_receivers() {
    assert_matches_interpreter(
        r#"
                #[derive(Clone)]
                struct Number { value: i32 }
                impl Copy for Number {}
                impl Number {
                    fn add(self, amount: i32) -> i32 { self.value + amount }
                    fn read(&self) -> i32 { self.value }
                }

                let add = Number { value: 40 }.add;
                add(2) + Number { value: 0 }.read()
            "#,
    );
    assert_matches_interpreter(
        r#"
                struct Counter { value: i32 }
                struct State { counter: Counter }
                impl Counter {
                    fn increment(&mut self) { self.value = self.value + 1; }
                }

                let mut state = State { counter: Counter { value: 40 } };
                state.counter.increment();
                state.counter.increment();
                state.counter.value
            "#,
    );
}

#[test]
fn compiles_qualified_method_values() {
    assert_matches_interpreter(
        r#"
                trait Read { fn read(&self) -> i32; }
                struct Number { value: i32 }
                impl Read for Number {
                    fn read(&self) -> i32 { self.value }
                }

                let read = <Number as Read>::read;
                let number = Number { value: 42 };
                read(&number)
            "#,
    );
}

#[test]
fn compiles_places_rooted_in_references() {
    assert_matches_interpreter(
        r#"
                struct Number { value: i32 }
                fn update(number: &mut Number) {
                    (*number).value = 40;
                    let value = &mut (*number).value;
                    *value = *value + 2;
                    let again = &mut *value;
                    *again = *again + 1;
                }

                let mut number = Number { value: 0 };
                update(&mut number);
                number.value - 1
            "#,
    );
}

#[test]
fn compiles_closures_with_shared_mutable_captures() {
    assert_matches_interpreter(
        r#"
                fn make_counter() -> fn() -> i32 {
                    let mut count = 0;
                    fn next() -> i32 {
                        count = count + 1;
                        count
                    }
                    next
                }

                let counter = make_counter();
                counter();
                counter()
            "#,
    );
}

#[test]
fn links_and_executes_core_imports() {
    let source = r#"
            core::assert(true);
            let text = "rils".to_string();
            let copied = Clone::clone(&text);
            let option = Some(copied);
            let missing: Option<i32> = None;
            if (option).is_some() && (missing).is_none() {
            let missing: Result<i32, string> = Err("missing".to_string());
            Some(40).unwrap_or(0) + missing.unwrap_or(2)
            } else {
                0
            }
        "#;
    assert_matches_interpreter(source);

    let module = compile(source).unwrap();
    let names = module
        .imports()
        .iter()
        .map(|import| import.name.as_str())
        .collect::<HashSet<_>>();
    assert_eq!(names, HashSet::from(["core::assert"]));
    assert_eq!(
        module
            .native_imports
            .iter()
            .map(|import| import.symbol.as_str())
            .collect::<HashSet<_>>(),
        HashSet::from([
            rils_builtins::builtin_member("Clone", "clone")
                .unwrap()
                .native_symbol
                .unwrap(),
            "core::option::option::is_some",
            "core::option::option::is_none",
            "core::option::option::unwrap_or",
            "core::result::result::unwrap_or",
            "core::str::str::to_string",
        ])
    );
    assert!(
        module
            .imports()
            .iter()
            .all(|import| import.abi_version == BYTECODE_HOST_ABI_VERSION)
    );
}

#[test]
fn migrated_vec_members_use_native_imports_without_host_imports() {
    let module = compile(
        r#"
            let mut values = Vec::from([1, 2]);
            values.push(3);
            values.len()
        "#,
    )
    .unwrap();

    assert_eq!(
        module.execute_value().unwrap(),
        Value::from(rils_execution::value::native_usize(3))
    );
    assert_eq!(
        module
            .imports()
            .iter()
            .map(|import| import.name.as_str())
            .collect::<Vec<_>>(),
        [] as [&str; 0]
    );
    let vector = rils_builtins::builtin("Vec").unwrap();
    let symbols = ["new", "push", "len"]
        .map(|name| vector.member(name).unwrap().native_symbol.unwrap())
        .into_iter()
        .collect::<HashSet<_>>();
    assert_eq!(
        module
            .native_imports
            .iter()
            .map(|import| import.symbol.as_str())
            .collect::<HashSet<_>>(),
        symbols
    );
}

#[test]
fn iterator_default_body_compiles_without_legacy_runtime_id() {
    let source = "let values = [1, 2, 3]; values.into_iter().count()";
    let module = compile(source).unwrap();
    assert_eq!(
        module.execute_value().unwrap(),
        Value::from(rils_execution::value::native_usize(3))
    );
    assert!(
        module
            .functions
            .iter()
            .any(|function| function
                .name
                .contains(&rils_frontend::builtin_default_function_name(
                    "Iterator", "count"
                )))
    );
}

#[test]
fn vec_is_empty_uses_native_body_without_legacy_runtime_id() {
    let source = "let values: Vec<i32> = Vec::new(); values.is_empty()";
    let module = compile(source).unwrap();
    assert_eq!(
        module.execute_value().unwrap(),
        Value::from(rils_execution::value::native_bool(true))
    );
    assert!(
        module
            .native_imports
            .iter()
            .any(|import| import.symbol.contains("is_empty"))
    );
}

#[test]
fn native_calls_include_legacy_adapters_and_survive_round_trip() {
    let source = "let present = Some(5); present.is_some() && Some(6).unwrap() == 6";
    let module = compile(source).unwrap();
    assert_eq!(module.native_imports.len(), 2);
    assert_eq!(
        module.native_imports[0].symbol,
        "core::option::option::is_some"
    );
    assert!(
        module
            .functions
            .iter()
            .flat_map(|function| &function.instructions)
            .any(|instruction| matches!(instruction.instruction, Instruction::CallNative { .. }))
    );
    assert_eq!(
        module.execute_value().unwrap(),
        crate::eval(source).unwrap()
    );

    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    assert_eq!(loaded.native_imports, module.native_imports);
    assert_eq!(
        loaded.execute_value().unwrap(),
        Value::from(rils_execution::value::native_bool(true))
    );

    let mut missing = loaded.clone();
    missing.native_imports[0].symbol = "core::option::option::missing".into();
    assert!(
        missing
            .verify()
            .unwrap_err()
            .message
            .contains("invalid native import")
    );
    let mut mismatched = loaded;
    mismatched.native_imports[0].signature.return_type = Type::I32;
    assert!(
        mismatched
            .verify()
            .unwrap_err()
            .message
            .contains("invalid native import")
    );

    let mut invalid_index = module.clone();
    let native_call = invalid_index
        .functions
        .iter_mut()
        .flat_map(|function| &mut function.instructions)
        .find(|instruction| matches!(instruction.instruction, Instruction::CallNative { .. }))
        .unwrap();
    if let Instruction::CallNative { import, .. } = &mut native_call.instruction {
        *import = usize::MAX;
    }
    assert!(
        invalid_index
            .verify()
            .unwrap_err()
            .message
            .contains("invalid native call operands")
    );

    let mut invalid_arity = module;
    let native_call = invalid_arity
        .functions
        .iter_mut()
        .flat_map(|function| &mut function.instructions)
        .find(|instruction| matches!(instruction.instruction, Instruction::CallNative { .. }))
        .unwrap();
    if let Instruction::CallNative { arguments, .. } = &mut native_call.instruction {
        arguments.clear();
    }
    assert!(
        invalid_arity
            .verify()
            .unwrap_err()
            .message
            .contains("invalid native call operands")
    );
}

#[test]
fn specialized_self_factory_imports_check_the_declared_owner() {
    let source = "<Vec<i32> as Default>::default()";
    let module = compile(source).unwrap();
    assert!(module.verify().is_ok());

    let mut wrong_owner = module.clone();
    wrong_owner.native_imports[0].signature.return_type = Type::Named {
        name: "HashSet".into(),
        arguments: vec![Type::I32],
    };
    assert!(
        wrong_owner
            .verify()
            .unwrap_err()
            .message
            .contains("invalid native import")
    );

    let mut duplicate = module;
    duplicate
        .native_imports
        .push(duplicate.native_imports[0].clone());
    assert!(
        duplicate
            .verify()
            .unwrap_err()
            .message
            .contains("invalid native import")
    );
}

#[test]
fn annotated_empty_constructor_keeps_its_concrete_native_return_type() {
    let module = compile("let values: Vec<i32> = Vec::new(); values").unwrap();
    let import = module
        .native_imports
        .iter()
        .find(|import| import.symbol.ends_with("::vec::new"))
        .expect("Vec constructor import");
    assert_eq!(
        import.signature.return_type,
        Type::Named {
            name: "Vec".into(),
            arguments: vec![Type::I32],
        }
    );
    assert!(import.specialized_self_factory_type().is_some());
}

#[test]
fn exported_callback_function_native_imports_are_verified() {
    let source = "fn id(value: i32) -> i32 { value } core::ops::apply_twice(3, id)";
    let module = compile(source).unwrap();
    assert_eq!(module.native_imports.len(), 1);
    assert_eq!(module.native_imports[0].symbol, "core::ops::apply_twice");
    assert!(
        module
            .functions
            .iter()
            .flat_map(|function| &function.instructions)
            .any(|instruction| {
                matches!(instruction.instruction, Instruction::CallNative { .. })
            })
    );
    assert_eq!(
        module.execute_value().unwrap(),
        Value::from(rils_execution::value::native_i32(3))
    );

    let mut restored = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    restored.native_imports[0].signature.return_type = Type::Unknown;
    assert!(
        restored
            .verify()
            .unwrap_err()
            .message
            .contains("invalid native import")
    );
}

#[test]
fn result_native_methods_use_the_symbol_import() {
    let source = "let value: Result<i32, string> = Ok(5); value.is_ok()";
    let module = compile(source).unwrap();
    assert_eq!(module.native_imports.len(), 1);
    assert_eq!(
        module.native_imports[0].symbol,
        "core::result::result::is_ok"
    );
    assert_eq!(
        module.execute_value().unwrap(),
        crate::eval(source).unwrap()
    );
}

#[test]
fn option_result_native_methods_and_global_helpers_match_interpreter() {
    let source = r#"
        let present = Some(1);
        let missing: Option<i32> = None;
        let success: Result<i32, string> = Ok(2);
        let failure: Result<i32, string> = Err("failed".to_string());
        let global_success: Result<i32, string> = Ok(3);
        let global_failure: Result<i32, string> = Err("failed".to_string());
        let extracted_success: Result<i32, string> = Ok(4);
        let extracted_failure: Result<i32, string> = Err("error".to_string());
        present.is_some() && missing.is_none()
            && success.is_ok() && failure.is_err()
            && extracted_success.ok().unwrap() == 4
            && extracted_failure.err().unwrap() == "error"
            && (Some(5)).is_some() && (missing).is_none()
            && (global_success).is_ok() && (global_failure).is_err()
    "#;
    let module = compile(source).unwrap();
    let symbols = module
        .native_imports
        .iter()
        .map(|import| import.symbol.as_str())
        .collect::<HashSet<_>>();
    assert_eq!(
        symbols,
        HashSet::from([
            "core::option::option::is_some",
            "core::option::option::is_none",
            "core::result::result::is_ok",
            "core::result::result::is_err",
            "core::result::result::ok",
            "core::result::result::err",
            "core::option::option::unwrap",
            "core::str::str::to_string",
        ])
    );
    assert_eq!(
        module.execute_value().unwrap(),
        crate::eval(source).unwrap()
    );
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    assert_eq!(
        loaded.execute_value().unwrap(),
        Value::from(rils_execution::value::native_bool(true))
    );
}

#[test]
fn string_methods_use_native_imports_without_legacy_ids() {
    let source = "let text = \"é\"; text.contains(\"é\") && text.len() == 2";
    let module = compile(source).unwrap();
    let symbols = module
        .native_imports
        .iter()
        .map(|import| import.symbol.as_str())
        .collect::<HashSet<_>>();
    assert_eq!(
        symbols,
        HashSet::from(["core::str::str::contains", "core::str::str::len"])
    );
    assert_eq!(
        module.execute_value().unwrap(),
        crate::eval(source).unwrap()
    );

    let bytes = module.to_bytes().unwrap();
    assert_eq!(u16::from_le_bytes([bytes[8], bytes[9]]), 9);
    let loaded = BytecodeModule::from_bytes(&bytes).unwrap();
    assert_eq!(
        loaded.execute_value().unwrap(),
        Value::from(rils_execution::value::native_bool(true))
    );
    let mut previous_format = bytes;
    previous_format[8..10].copy_from_slice(&8u16.to_le_bytes());
    assert!(
        BytecodeModule::from_bytes(&previous_format)
            .err()
            .unwrap()
            .message
            .contains("unsupported bytecode format version 8")
    );
}

#[test]
fn numeric_intrinsics_compile_as_verified_symbol_imports() {
    let source = "let sum = 2i32.checked_add(3).unwrap(); let converted = i32::try_from(5i64).unwrap(); sum == converted && (-1f64).sqrt().is_nan()";
    let module = compile(source).unwrap();
    let symbols = module
        .native_imports
        .iter()
        .map(|import| import.symbol.as_str())
        .collect::<HashSet<_>>();
    assert!(symbols.contains("core::integer::checked_add"));
    assert!(symbols.contains("core::integer::i32::try_from"));
    assert!(symbols.contains("core::float::sqrt"));
    assert!(symbols.contains("core::float::is_nan"));
    assert_eq!(
        module.execute_value().unwrap(),
        Value::from(rils_execution::value::native_bool(true))
    );
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    assert_eq!(
        loaded.execute_value().unwrap(),
        Value::from(rils_execution::value::native_bool(true))
    );
    let mut invalid = loaded;
    let import = invalid
        .native_imports
        .iter_mut()
        .find(|import| import.symbol == "core::integer::i32::try_from")
        .unwrap();
    import.symbol = "core::integer::invalid::try_from".into();
    assert!(invalid.verify().is_err());
}

#[test]
fn runtime_function_imports_come_from_the_builtin_catalog() {
    let registered = super::core_imports::core_imports()
        .into_iter()
        .map(|(name, _)| name)
        .collect::<std::collections::BTreeSet<_>>();
    for declaration in rils_builtins::BUILTINS {
        if declaration.kind == rils_builtins::BuiltinKind::Function
            && declaration.backend == rils_builtins::BuiltinBackend::Runtime
        {
            assert!(
                registered.contains(declaration.path),
                "{}",
                declaration.path
            );
        }
    }
    for declaration in rils_builtins::BUILTINS {
        if let Some(symbol) = declaration.native_symbol {
            assert!(matches!(
                super::core_imports::resolve_core_import(declaration.path),
                Some(super::core_imports::CoreImport::Native(resolved)) if resolved == symbol
            ));
        }
    }
}

#[test]
fn compiles_and_executes_standard_native_macros() {
    let module = compile(
        r#"
            print!("");
            println!();
            assert!(true, "must remain true");
            42
        "#,
    )
    .unwrap();
    let mut host = BytecodeHost::standard();
    host.enable_standard_io().unwrap();
    assert_eq!(
        module.execute_value_with_host(&host).unwrap(),
        Value::from(rils_execution::value::native_i32(42))
    );

    let failure = compile("assert!(false, \"expected failure\")")
        .unwrap()
        .execute_value()
        .unwrap_err();
    assert!(failure.message.contains("expected failure"));
}

#[test]
fn compiles_vec_construction_methods_and_owned_iteration() {
    assert_matches_interpreter(
        r#"
                let mut values = Vec::from([1, 2]);
                values.push(3);
                let popped = values.pop();
                assert!(values.len() == 2);
                let mut total = popped.unwrap() + 2;
                for value in values {
                    total = total + value;
                }
                total
            "#,
    );
    assert_matches_interpreter(
        r#"
                let mut values: Vec<i32> = Vec::new();
                values.push(40);
                values.push(2);
                values.pop().unwrap()
            "#,
    );
}

#[test]
fn compiles_hash_collections_with_interpreter_parity() {
    assert_matches_interpreter(
        r#"
            let mut inferred: HashMap<string, i32> = std::collections::HashMap::new();
            let key = "answer".to_string();
            inferred.insert(key.clone(), 42);
            inferred.get_cloned(&key).unwrap()
        "#,
    );
    assert_matches_interpreter(
        r#"
            let mut values: HashMap<string, i32> = HashMap::new();
            let key = "answer".to_string();
            values.insert(key.clone(), 40);
            values.insert(key.clone(), 42);
            assert!(values.contains_key(&key));
            let result = values.get_cloned(&key).unwrap();
            assert!(values.remove(&key).unwrap() == 42);
            result
        "#,
    );
    assert_matches_interpreter(
        r#"
            let mut left: HashSet<i32> = HashSet::new();
            let mut right: HashSet<i32> = HashSet::new();
            left.insert(1);
            left.insert(2);
            right.insert(2);
            right.insert(3);
            left.union(&right).len()
                + left.intersection(&right).len()
                + left.difference(&right).len()
        "#,
    );
    assert_matches_interpreter(
        r#"
            let mut map: HashMap<i32, i32> = HashMap::new();
            map.insert(1, 20);
            map.insert(2, 22);
            let mut total = 0;
            for entry in map {
                total = total + entry.1;
            }
            let mut set: HashSet<i32> = HashSet::new();
            set.insert(3);
            set.insert(4);
            for value in set {
                total = total + value;
            }
            total
        "#,
    );
    assert_matches_interpreter(
        r#"
            fn add(total: i32, value: i32) -> i32 { total + value }
            let mut map: HashMap<i32, i32> = HashMap::new();
            map.insert(1, 10);
            map.insert(2, 20);
            let value_total = map.values_cloned().fold(0, add);
            let key_total = map.keys_cloned().fold(0, add);
            value_total + key_total
        "#,
    );
}

#[test]
fn compiles_custom_iterator_and_into_iterator_traits() {
    assert_matches_interpreter(
        r#"
                struct Counter { current: i32 }
                impl Iterator for Counter {
                    type Item = i32;
                    fn next(&mut self) -> Option<i32> {
                        if self.current < 3 {
                            let current = self.current;
                            self.current = current + 1;
                            Some(current)
                        } else {
                            None
                        }
                    }
                }
                let mut counter = Counter { current: 0 }.into_iter();
                let mut other = <Counter as IntoIterator>::into_iter(Counter { current: 0 });
                let mut projected: <Counter as IntoIterator>::IntoIter = Counter { current: 0 };
                let item: <Counter as IntoIterator>::Item = 4;
                counter.next().unwrap() + counter.next().unwrap() + other.next().unwrap() + projected.next().unwrap() + item
            "#,
    );
    assert_matches_interpreter(
        "{ let mut values = (0..3).into_iter(); values.next().unwrap() + values.next().unwrap() }",
    );
    assert_matches_interpreter(
        "{ let mut values = <Range<i32> as IntoIterator>::into_iter(0..3); values.next().unwrap() + values.next().unwrap() }",
    );
    assert_matches_interpreter("{ let item: <Range<i32> as IntoIterator>::Item = 1; item }");
    assert_matches_interpreter("{ let item: <Vec<i32> as IntoIterator>::Item = 1; item }");
    assert_matches_interpreter(
        r#"
                struct CounterRange { current: i32, end: i32 }

                impl Iterator for CounterRange {
                    type Item = i32;
                    fn next(&mut self) -> Option<i32> {
                        if self.current < self.end {
                            let value = self.current;
                            let end = self.end;
                            *self = CounterRange { current: value + 1, end: end };
                            Some(value)
                        } else {
                            None
                        }
                    }
                }

                let mut total = 0;
                for value in CounterRange { current: 1, end: 7 } {
                    total = total + value;
                }
                total
            "#,
    );
    assert_matches_interpreter(
        r#"
                struct CounterRange { current: i32, end: i32 }
                struct CountTo { end: i32 }

                impl Iterator for CounterRange {
                    type Item = i32;
                    fn next(&mut self) -> Option<i32> {
                        if self.current < self.end {
                            let value = self.current;
                            let end = self.end;
                            *self = CounterRange { current: value + 1, end: end };
                            Some(value)
                        } else {
                            None
                        }
                    }
                }

                impl IntoIterator for CountTo {
                    type Item = i32;
                    type IntoIter = CounterRange;
                    fn into_iter(self) -> CounterRange {
                        CounterRange { current: 0, end: self.end }
                    }
                }

                let mut total = 0;
                for value in CountTo { end: 5 } {
                    total = total + value;
                }
                total
            "#,
    );
}

#[test]
fn inherent_into_iter_precedes_blanket_trait_method() {
    assert_matches_interpreter(
        r#"
            struct Counter;
            impl Iterator for Counter {
                type Item = i32;
                fn next(&mut self) -> Option<i32> { None }
            }
            impl Counter {
                fn into_iter(self) -> i32 { 42 }
            }
            (Counter {}).into_iter()
        "#,
    );
}

#[test]
fn rejects_explicit_into_iterator_for_an_iterator() {
    let error = match compile(
        r#"
            struct Counter { current: i32 }
            impl Iterator for Counter {
                type Item = i32;
                fn next(&mut self) -> Option<i32> { None }
            }
            impl IntoIterator for Counter {
                type Item = i32;
                type IntoIter = Counter;
                fn into_iter(self) -> Counter { self }
            }
            0
        "#,
    ) {
        Ok(_) => panic!("the standard blanket implementation already covers Counter"),
        Err(error) => error,
    };
    assert!(error.message.contains("blanket implementation"), "{error}");
}

#[test]
fn rejects_blanket_into_iterator_ufcs_for_non_iterators() {
    let source = "struct Plain; <Plain as IntoIterator>::into_iter((Plain {}))";
    assert!(rils_runtime::eval(source).is_err());
    let error = match compile(source) {
        Ok(_) => panic!("Plain is not an iterator"),
        Err(error) => error,
    };
    assert!(
        error
            .message
            .contains("does not implement required trait `IntoIterator`"),
        "{error}"
    );

    let invalid_projection =
        "struct Plain; let value: <Plain as IntoIterator>::IntoIter = Plain {}; value";
    assert!(rils_runtime::eval(invalid_projection).is_err());
    assert!(compile(invalid_projection).is_err());
}

#[test]
fn compiles_borrowed_indexed_iteration_with_interpreter_parity() {
    for source in [
        "{ let values = [2, 3, 5]; let mut iter = values.iter(); let first = iter.next().unwrap(); if values.len() == 3 { *first } else { 0 } }",
        "{ let mut values: Vec<i32> = Vec::new(); values.push(4); values.push(7); let mut sum = 0; for value in values.iter() { sum = sum + *value; } if values.len() == 2 { sum } else { 0 } }",
        "{ let values = [2, 3, 5]; let count = values.iter().count(); if count == 3usize && values.len() == 3usize { 3 } else { 0 } }",
    ] {
        assert_matches_interpreter(source);
    }
}

#[test]
fn compiles_owned_indexed_iteration_with_interpreter_parity() {
    for source in [
        "{ let values = [2, 3, 5]; let mut iter = values.into_iter(); let first = iter.next().unwrap(); let rest = iter.collect_vec(); first + rest[0] }",
        "{ let mut values: Vec<i32> = Vec::new(); values.push(4); values.push(7); let mut iter = values.into_iter(); iter.nth(1usize).unwrap() }",
        "{ let values = [2, 3, 5]; let mut sum = 0; for item in values { sum = sum + item; } sum }",
    ] {
        assert_matches_interpreter(source);
    }
}

#[test]
fn compiles_borrowed_map_and_set_iteration_with_interpreter_parity() {
    for source in [
        "{ let mut map: HashMap<i32, i32> = HashMap::new(); map.insert(1, 10); map.insert(2, 20); let mut sum = 0; for entry in map.iter() { sum = sum + *entry.0 + *entry.1; } if map.len() == 2usize { sum } else { 0 } }",
        "{ let mut map: BTreeMap<i32, i32> = BTreeMap::new(); map.insert(2, 20); map.insert(1, 10); let mut iter = map.iter(); let first = iter.next().unwrap(); if map.len() == 2usize { *first.0 + *first.1 } else { 0 } }",
        "{ let mut set: HashSet<i32> = HashSet::new(); set.insert(2); set.insert(3); let mut sum = 0; for item in set.iter() { sum = sum + *item; } if set.len() == 2usize { sum } else { 0 } }",
        "{ let mut set: BTreeSet<i32> = BTreeSet::new(); set.insert(3); set.insert(2); let mut iter = set.iter(); let first = iter.next().unwrap(); if set.len() == 2usize { *first } else { 0 } }",
    ] {
        assert_matches_interpreter(source);
    }
}

#[test]
fn rejects_unlinked_unauthorized_and_incompatible_imports() {
    let module = compile("core::assert(true)").unwrap();

    let host = BytecodeHost::new(BYTECODE_HOST_ABI_VERSION);
    let error = module.execute_value_with_host(&host).unwrap_err();
    assert!(error.message.contains("not authorized"));

    let mut missing = BytecodeHost::new(BYTECODE_HOST_ABI_VERSION);
    missing.allow_capability("core");
    let error = module.execute_value_with_host(&missing).unwrap_err();
    assert!(error.message.contains("missing bytecode import"));

    let mut incompatible = BytecodeHost::new(BYTECODE_HOST_ABI_VERSION);
    incompatible.allow_capability("core");
    incompatible
        .register_function(
            "core::assert",
            FunctionSignature::fixed(Vec::new(), Type::String),
            "core",
            |_| Ok(Value::from(rils_execution::value::native_string("invalid"))),
        )
        .unwrap();
    let error = module.execute_value_with_host(&incompatible).unwrap_err();
    assert!(error.message.contains("signature mismatch"));

    let mut wrong_abi = BytecodeHost::new(BYTECODE_HOST_ABI_VERSION + 1);
    wrong_abi.allow_capability("core");
    let error = module.execute_value_with_host(&wrong_abi).unwrap_err();
    assert!(error.message.contains("requires host ABI"));
}

#[test]
fn compiles_validates_and_executes_custom_host_contract_imports() {
    let mut contract = HostContract::new();
    contract
        .register_function(
            100,
            "unity_engine::math::add",
            FunctionSignature::fixed(vec![Type::I32, Type::I32], Type::I32),
            "unity.math",
        )
        .unwrap();
    contract
        .register_function(
            101,
            "unity_engine::math::one",
            FunctionSignature::fixed(Vec::new(), Type::I32),
            "unity.math",
        )
        .unwrap();

    let module =
        compile_with_host("use unity_engine::math::*; add(20, 21) + one()", &contract).unwrap();
    assert_eq!(module.imports().len(), 2);
    assert!(
        module
            .imports()
            .iter()
            .all(|import| import.capability == "unity.math")
    );

    let mut host = BytecodeHost::new(BYTECODE_HOST_ABI_VERSION);
    host.allow_capability("unity.math");
    host.register_function(
        "unity_engine::math::add",
        FunctionSignature::fixed(vec![Type::I32, Type::I32], Type::I32),
        "unity.math",
        |arguments| match arguments {
            [left, right] => match (
                left.get_cloned::<i32>().ok(),
                right.get_cloned::<i32>().ok(),
            ) {
                (Some(left), Some(right)) => {
                    Ok(Value::from(rils_execution::value::native_i32(left + right)))
                }
                _ => Err("unexpected arguments".into()),
            },
            _ => Err("unexpected arguments".into()),
        },
    )
    .unwrap();
    host.register_function(
        "unity_engine::math::one",
        FunctionSignature::fixed(Vec::new(), Type::I32),
        "unity.math",
        |_| Ok(Value::from(rils_execution::value::native_i32(1))),
    )
    .unwrap();

    module.validate_host(&host).unwrap();
    assert_eq!(
        module.execute_value_with_host(&host).unwrap(),
        Value::from(rils_execution::value::native_i32(42))
    );

    let image = module.to_bytes().unwrap();
    let loaded = BytecodeModule::from_bytes(&image).unwrap();
    loaded.validate_host(&host).unwrap();
    assert_eq!(
        loaded.execute_value_with_host(&host).unwrap(),
        Value::from(rils_execution::value::native_i32(42))
    );
}

#[test]
fn links_distinct_host_overloads_by_name_and_signature() {
    let mut contract = HostContract::new();
    contract
        .register_function(
            110,
            "unity_engine::math::pick",
            FunctionSignature::fixed(vec![Type::I32], Type::I32),
            "unity.math",
        )
        .unwrap();
    contract
        .register_function(
            111,
            "unity_engine::math::pick",
            FunctionSignature::fixed(
                vec![Type::Float(FloatType::F32)],
                Type::Float(FloatType::F32),
            ),
            "unity.math",
        )
        .unwrap();

    let module = compile_with_host(
        "let selected: i32 = unity_engine::math::pick(20i32); \
         let ignored: f32 = unity_engine::math::pick(2.0f32); selected",
        &contract,
    )
    .unwrap();
    assert_eq!(module.imports().len(), 2);

    let mut host = BytecodeHost::new(BYTECODE_HOST_ABI_VERSION);
    host.allow_capability("unity.math");
    host.register_function(
        "unity_engine::math::pick",
        FunctionSignature::fixed(vec![Type::I32], Type::I32),
        "unity.math",
        |arguments| match arguments {
            [value] => value
                .get_cloned::<i32>()
                .ok()
                .map(|value| Value::from(rils_execution::value::native_i32(value + 1)))
                .ok_or_else(|| "unexpected integer overload arguments".into()),
            _ => Err("unexpected integer overload arguments".into()),
        },
    )
    .unwrap();
    host.register_function(
        "unity_engine::math::pick",
        FunctionSignature::fixed(
            vec![Type::Float(FloatType::F32)],
            Type::Float(FloatType::F32),
        ),
        "unity.math",
        |arguments| match arguments {
            [value] => value
                .get_cloned::<f32>()
                .ok()
                .map(|value| Value::from(rils_execution::value::native_f32(value + 0.5)))
                .ok_or_else(|| "unexpected float overload arguments".into()),
            _ => Err("unexpected float overload arguments".into()),
        },
    )
    .unwrap();

    assert_eq!(
        module.execute_value_with_host(&host).unwrap(),
        Value::from(rils_execution::value::native_i32(21))
    );
}

#[test]
fn custom_host_contract_participates_in_static_type_checking() {
    let mut contract = HostContract::new();
    contract
        .register_function(
            101,
            "unity_engine::time::scale",
            FunctionSignature::fixed(
                vec![Type::Float(FloatType::F32)],
                Type::Float(FloatType::F32),
            ),
            "unity.time",
        )
        .unwrap();

    let module = compile_with_host("unity_engine::time::scale(2.5)", &contract).unwrap();
    let mut host = BytecodeHost::new(BYTECODE_HOST_ABI_VERSION);
    host.allow_capability("unity.time");
    host.register_function(
        "unity_engine::time::scale",
        FunctionSignature::fixed(
            vec![Type::Float(FloatType::F32)],
            Type::Float(FloatType::F32),
        ),
        "unity.time",
        |arguments| match arguments {
            [value] => value
                .get_cloned::<f32>()
                .ok()
                .map(|value| Value::from(rils_execution::value::native_f32(value * 2.0)))
                .ok_or_else(|| "unexpected arguments".into()),
            _ => Err("unexpected arguments".into()),
        },
    )
    .unwrap();
    assert_eq!(
        module.execute_value_with_host(&host).unwrap(),
        Value::from(rils_execution::value::native_f32(5.0))
    );

    let error = match compile_with_host("unity_engine::time::scale(true)", &contract) {
        Ok(_) => panic!("host argument type mismatch should fail"),
        Err(error) => error,
    };
    assert!(error.message.contains("argument"));
}

#[test]
fn rejects_host_contract_with_incompatible_abi_before_lowering() {
    let contract = HostContract::with_versions(BYTECODE_HOST_ABI_VERSION + 1, 1).unwrap();
    let error = match compile_with_host("40 + 2", &contract) {
        Ok(_) => panic!("incompatible host ABI should fail"),
        Err(error) => error,
    };
    assert!(error.message.contains("incompatible"));
}

#[test]
fn standard_fs_imports_require_explicit_capability() {
    let source = r#"
            let missing = std::fs::read_to_string(
                "rils-bytecode-file-that-should-never-exist.txt"
            );
            (missing).is_err()
        "#;
    let module = compile(source).unwrap();
    assert!(
        module.imports().iter().any(
            |import| import.name == "std::fs::read_to_string" && import.capability == "std::fs"
        )
    );

    let error = module.execute_value().unwrap_err();
    assert!(error.message.contains("std::fs") && error.message.contains("not authorized"));

    let mut host = BytecodeHost::standard();
    host.enable_standard_fs().unwrap();
    let compiled = module.execute_value_with_host(&host).unwrap();
    assert_eq!(compiled, crate::eval(source).unwrap());
}

#[test]
fn compiles_nested_recursive_functions() {
    assert_matches_interpreter(
        r#"
                fn calculate(value: i32) -> i32 {
                    fn factorial(value: i32) -> i32 {
                        if value <= 1 { return 1; }
                        value * factorial(value - 1)
                    }
                    factorial(value)
                }
                calculate(6)
            "#,
    );
}

#[test]
fn compiles_nested_calls_and_owned_arguments() {
    assert_matches_interpreter(
        r#"
                fn add_one(n: i32) -> i32 { n + 1 }
                fn twice(n: i32) -> i32 { add_one(add_one(n)) }
                twice(40)
            "#,
    );
    assert_matches_interpreter(
        r#"
                fn identity(value: string) -> string { value }
                let text = "owned".to_string();
                identity(text)
            "#,
    );
}

#[test]
fn compiles_tuple_array_repeat_and_range_values() {
    assert_matches_interpreter("(1, true, \"value\")");
    assert_matches_interpreter("[1, 2, 3]");
    assert_matches_interpreter("[7; 4]");
    assert_matches_interpreter("2..8");
    assert_matches_interpreter(
        r#"
                let tuple = (10, 20, 30);
                let values = [1, 2, 3];
                tuple.1 + values[2]
            "#,
    );
}

#[test]
fn compiles_for_ranges_arrays_break_and_continue() {
    assert_matches_interpreter(
        r#"
                let mut total = 0;
                for value in 0..10 {
                    if value == 7 { break; }
                    if value % 2 == 0 { continue; }
                    total = total + value;
                }
                total
            "#,
    );
    assert_matches_interpreter(
        r#"
                let found = {
                    for value in [2, 4, 6, 8] {
                        if value > 5 { break value; }
                    }
                };
                found
            "#,
    );
}

#[test]
fn compiles_array_index_and_tuple_field_assignment() {
    assert_matches_interpreter(
        r#"
                let mut values = [1, 2, 3];
                values[1] = 9;
                values[1]
            "#,
    );
    assert_matches_interpreter(
        r#"
                let mut pair = ("left", "right");
                pair.1 = "updated";
                pair.1
            "#,
    );

    let module = compile("let values = [1]; values[2]").unwrap();
    let error = module.execute_value().unwrap_err();
    assert!(error.message.contains("out of bounds"));
}

#[test]
fn compiles_option_result_and_question_mark() {
    assert_matches_interpreter("Some(42)");
    assert_matches_interpreter("let item: Option<i32> = None; item");
    assert_matches_interpreter("let value: Result<string, i32> = Ok(\"value\".to_string()); value");
    assert_matches_interpreter("let value: Result<string, i32> = Err(7); value");

    let source = r#"
            fn read(flag: bool) -> Result<i32, string> {
                if flag { Ok(20) } else { Err("missing".to_string()) }
            }

            fn double(flag: bool) -> Result<i32, string> {
                let value = read(flag)?;
                Ok(value * 2)
            }

            double(true)
        "#;
    assert_matches_interpreter(source);
    assert_matches_interpreter(&source.replace("double(true)", "double(false)"));
}

#[test]
fn compiles_match_literals_options_results_and_bindings() {
    assert_matches_interpreter(
        r#"
                let value = Some(21);
                match value {
                    Some(inner) => inner * 2,
                    None => 0,
                }
            "#,
    );
    assert_matches_interpreter(
        r#"
                let value: Result<string, string> = Err("failed".to_string());
                match value {
                    Ok(inner) => inner,
                    Err(message) => message,
                }
            "#,
    );
    assert_matches_interpreter(
        r#"
                let value = 2;
                match value {
                    0 => "zero",
                    1 => "one",
                    other => if other > 1 { "many" } else { "negative" },
                }
            "#,
    );
}

#[test]
fn compiles_type_aliases_and_type_erased_generic_functions() {
    assert_matches_interpreter(
        r#"
                type Number = i32;
                type Alias<T> = T;

                fn identity<T: Clone>(value: T) -> T { value }
                let left: Number = identity(20);
                let right: Alias<i32> = identity(22);
                (left, right)
            "#,
    );
}

#[test]
fn compiles_local_and_element_borrows_and_dereference_assignment() {
    assert_matches_interpreter(
        r#"
                fn increment(value: &mut i32) { *value = *value + 1; }
                fn run() -> i32 {
                    let mut value = 40;
                    increment(&mut value);
                    let shared = &value;
                    *shared + 1
                }
                run()
            "#,
    );
    assert_matches_interpreter(
        r#"
                fn run() -> i32 {
                    let mut values = [1, 2, 3];
                    let reference = &mut values[1];
                    *reference = 9;
                    values[1]
                }
                run()
            "#,
    );
    assert_matches_interpreter(
        r#"
                fn run() -> string {
                    let text = "owned".to_string();
                    { let reference = &text; }
                    text
                }
                run()
            "#,
    );
}

#[test]
fn compiles_struct_fields_borrows_and_enum_patterns() {
    assert_matches_interpreter(
        r#"
                struct Point { x: i32, y: i32 }
                fn run() -> i32 {
                    let mut point = Point { x: 1, y: 2 };
                    let x = &mut point.x;
                    *x = 10;
                    point.y = 5;
                    point.x + point.y
                }
                run()
            "#,
    );
    assert_matches_interpreter(
        r#"
                enum Message {
                    Quit,
                    Value(i32),
                    Move { x: i32, y: i32 },
                }
                let first = Message::Value(21);
                let second = Message::Move { x: 10, y: 11 };
                let left = match first {
                    Message::Value(value) => value,
                    _ => 0,
                };
                let right = match second {
                    Message::Move { x, y } => x + y,
                    _ => 0,
                };
                left + right
            "#,
    );
    assert_matches_interpreter(
        r#"
                enum State { Ready, Waiting }
                match State::Ready {
                    State::Ready => 1,
                    State::Waiting => 0,
                }
            "#,
    );
}

#[test]
fn indexed_record_fields_round_trip_and_reject_invalid_indices() {
    let source = r#"
        struct Point { x: i32, y: i32 }
        struct Decoy { x: i32, y: i32 }
        fn run() -> i32 {
            let mut point = Point { x: 1, y: 2 };
            let x = &mut point.x;
            *x = 10;
            point.y = 5;
            point.x + point.y
        }
        run()
    "#;
    let module = compile(source).unwrap();
    let indexed_places = |module: &BytecodeModule| {
        module
            .functions
            .iter()
            .flat_map(|function| &function.instructions)
            .filter_map(|instruction| match &instruction.instruction {
                Instruction::TakePlace { place, .. }
                | Instruction::BorrowPlace { place, .. }
                | Instruction::StorePlace { place, .. } => Some(place),
                _ => None,
            })
            .flat_map(|place| &place.projections)
            .filter(|projection| matches!(projection, BytecodeProjection::RecordField { .. }))
            .count()
    };
    assert!(indexed_places(&module) >= 3);
    assert_matches_interpreter(source);
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    assert_eq!(indexed_places(&loaded), indexed_places(&module));
    assert_eq!(
        loaded.execute_value().unwrap(),
        Value::from(rils_execution::value::native_i32(15))
    );

    let mut wrong_type = loaded.clone();
    let decoy_id = wrong_type
        .types
        .iter()
        .position(|ty| matches!(ty, RuntimeType::Struct(definition) if definition.name == "Decoy"))
        .unwrap();
    let wrong_projection = wrong_type
        .functions
        .iter_mut()
        .flat_map(|function| &mut function.instructions)
        .find_map(|instruction| match &mut instruction.instruction {
            Instruction::TakePlace { place, .. }
            | Instruction::BorrowPlace { place, .. }
            | Instruction::StorePlace { place, .. } => place
                .projections
                .iter_mut()
                .find(|projection| matches!(projection, BytecodeProjection::RecordField { .. })),
            _ => None,
        })
        .unwrap();
    let BytecodeProjection::RecordField { type_id, .. } = wrong_projection else {
        unreachable!()
    };
    *type_id = decoy_id;
    wrong_type.verify().unwrap();
    assert!(wrong_type.execute_value().is_err());

    let mut invalid = loaded;
    let projection = invalid
        .functions
        .iter_mut()
        .flat_map(|function| &mut function.instructions)
        .find_map(|instruction| match &mut instruction.instruction {
            Instruction::TakePlace { place, .. }
            | Instruction::BorrowPlace { place, .. }
            | Instruction::StorePlace { place, .. } => place
                .projections
                .iter_mut()
                .find(|projection| matches!(projection, BytecodeProjection::RecordField { .. })),
            _ => None,
        })
        .unwrap();
    let BytecodeProjection::RecordField { index, .. } = projection else {
        unreachable!()
    };
    *index = usize::MAX;
    assert!(invalid.verify().is_err());
}

#[test]
fn compiles_nested_struct_field_places() {
    assert_matches_interpreter(
        r#"
            struct Leaf { value: i32 }
            struct Branch { leaf: Leaf }
            struct Tree { branch: Branch }

            let mut tree = Tree {
                branch: Branch { leaf: Leaf { value: 20 } }
            };
            let first = tree.branch.leaf.value;
            tree.branch.leaf.value = first + 1;
            {
                let value = &mut tree.branch.leaf.value;
                *value = *value + 21;
            }
            tree.branch.leaf.value
        "#,
    );
}

#[test]
fn compiles_mixed_nested_field_and_index_places() {
    assert_matches_interpreter(
        r#"
            struct Group { values: [i32; 2] }

            let mut groups = Vec::from([
                Group { values: [1, 2] },
                Group { values: [3, 4] }
            ]);
            let group = 1;
            let item = 0;
            groups[group].values[item] = 20;
            {
                let selected = &mut groups[group].values[1];
                *selected = *selected + 18;
            }
            groups[group].values[item] + groups[group].values[1]
        "#,
    );
}

#[test]
fn compiles_associated_functions_and_all_self_receivers() {
    assert_matches_interpreter(
        r#"
                struct Counter { value: i32 }
                impl Counter {
                    fn new(value: i32) -> Self { Counter { value: value } }
                    fn get(&self) -> i32 { self.value }
                    fn add(&mut self, amount: i32) {
                        let next = self.value + amount;
                        *self = Counter { value: next };
                    }
                    fn into_value(self) -> i32 { self.value }
                }

                let mut counter = Counter::new(10);
                counter.add(5);
                let current = counter.get();
                current + counter.into_value()
            "#,
    );
    assert_matches_interpreter(
        r#"
                enum Number { Value(i32) }
                impl Number {
                    fn read(self) -> i32 {
                        match self { Number::Value(value) => value }
                    }
                }
                let number = Number::Value(42);
                number.read()
            "#,
    );
}

#[test]
fn compiles_trait_impl_dispatch_and_ufcs() {
    assert_matches_interpreter(
        r#"
                trait Value { fn value(&self) -> i32; }
                struct Number { inner: i32 }
                impl Value for Number {
                    fn value(&self) -> i32 { self.inner }
                }

                let number = Number { inner: 21 };
                number.value() + <Number as Value>::value(&number)
            "#,
    );
}

#[test]
fn compiles_inline_modules_qualified_calls_and_use_aliases() {
    assert_matches_interpreter(
        r#"
                mod math {
                    fn increment(value: i32) -> i32 { value + 1 }
                    pub fn add(left: i32, right: i32) -> i32 {
                        increment(left + right - 1)
                    }
                }

                use math::add as sum;
                sum(20, 21) + math::add(0, 1)
            "#,
    );

    assert_matches_interpreter(
        r#"
                mod outer {
                    pub mod inner {
                        pub fn answer() -> i32 { 42 }
                    }
                }
                outer::inner::answer()
            "#,
    );

    assert_matches_interpreter(
        r#"
                mod first {
                    fn answer() -> i32 { 20 }
                    pub fn value() -> i32 { answer() }
                }
                mod second {
                    fn answer() -> i32 { 22 }
                    pub fn value() -> i32 { answer() }
                }
                first::value() + second::value()
            "#,
    );
}

#[test]
fn grouped_and_glob_imports_match_interpreter() {
    assert_matches_interpreter(
        r#"
            mod api {
                pub fn alpha() -> i32 { 10 }
                pub fn beta() -> i32 { 11 }
                pub mod nested {
                    pub fn delta() -> i32 { 9 }
                    pub fn epsilon() -> i32 { 12 }
                }
            }
            use api::{alpha, beta as b, nested::{delta, epsilon}};
            alpha() + b() + delta() + epsilon()
        "#,
    );
    assert_matches_interpreter(
        r#"
            mod api {
                pub fn left() -> i32 { 20 }
                pub fn right() -> i32 { 22 }
                fn hidden() -> i32 { 100 }
            }
            use api::*;
            left() + right()
        "#,
    );
    assert_matches_interpreter(
        r#"
            mod model { pub struct Point { pub value: i32 } }
            use model::*;
            let point = Point { value: 42 };
            point.value
        "#,
    );
    assert_matches_interpreter(
        r#"
            mod api {
                pub mod nested { pub fn answer() -> i32 { 42 } }
            }
            use api::*;
            nested::answer()
        "#,
    );
    assert_matches_interpreter(
        r#"
            mod api {
                pub mod nested { pub fn answer() -> i32 { 42 } }
            }
            use api::nested as n;
            n::answer()
        "#,
    );

    let error = compile(
        r#"
            mod api { fn hidden() -> i32 { 42 } }
            use api::*;
            hidden()
        "#,
    )
    .err()
    .expect("glob import must not expose private members");
    assert!(error.message.contains("hidden"));
}

#[test]
fn compiles_module_qualified_nominal_types() {
    assert_matches_interpreter(
        r#"
                mod model {
                    pub struct Point { pub value: i32 }
                    pub enum Message { Value { value: i32 } }
                }

                let point = model::Point { value: 20 };
                let message = model::Message::Value { value: 22 };
                match message {
                    model::Message::Value { value } => point.value + value,
                    _ => 0,
                }
            "#,
    );
}

#[test]
fn compiles_impls_declared_inside_modules() {
    assert_matches_interpreter(
        r#"
                mod model {
                    pub struct Number { value: i32 }
                    pub trait Read { fn read(&self) -> i32; }

                    impl Number {
                        fn new(value: i32) -> Self { Self { value: value } }
                        pub fn twenty() -> Self { Self::new(20) }
                        pub fn add(&mut self, amount: i32) {
                            let next = self.value + amount;
                            *self = Number { value: next };
                        }
                    }

                    impl Read for Number {
                        fn read(&self) -> i32 { self.value }
                    }

                    pub fn read_again(number: &Number) -> i32 {
                        <Number as Read>::read(number)
                    }
                }

                let mut number = model::Number::twenty();
                number.add(1);
                number.read() + model::read_again(&number)
            "#,
    );
}

#[test]
fn compile_file_loads_external_modules() {
    let directory =
        std::env::temp_dir().join(format!("rils-bytecode-module-test-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let root = directory.join("main.rils");
    let module = directory.join("math.rils");
    std::fs::write(&root, "mod math; use math::answer; answer()").unwrap();
    std::fs::write(&module, "pub fn answer() -> i32 { 42 }").unwrap();

    let compiled = crate::compile_file(&root).expect("file module should compile");
    assert_eq!(
        compiled.execute_value().unwrap(),
        Value::from(rils_execution::value::native_i32(42))
    );

    std::fs::remove_file(root).unwrap();
    std::fs::remove_file(module).unwrap();
    std::fs::remove_dir(directory).unwrap();
}

#[test]
fn rejects_static_errors_and_unsupported_features() {
    let static_error = compile("let value = missing;")
        .err()
        .expect("unknown names must be rejected");
    assert!(
        static_error.message.contains("missing"),
        "unexpected diagnostic: {}",
        static_error.message
    );

    let ownership_error = compile(
        "fn outer(value: &i32) { fn inner() { *value } inner } let value = 1; outer(&value)",
    )
    .err()
    .expect("closures cannot capture local references");
    assert!(ownership_error.message.contains("capture local references"));

    let borrowed_method = compile(
        "struct Value { inner: i32 } impl Value { fn read(&self) -> i32 { self.inner } } let value = Value { inner: 1 }; let read = value.read; read()",
    )
    .err()
    .expect("bound method values cannot retain a local reference");
    assert!(borrowed_method.message.contains("bound method values"));
}
