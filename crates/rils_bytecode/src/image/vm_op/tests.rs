//! Unit tests for 16-byte `VmOp` layout, link-time superinstruction fusion, static field folding,
//! `Nop` compaction, basic-block step accounting, and AST-interpreter semantic parity.

use rils_execution::ExecutionLimits;
use rils_runtime::Engine;

use super::{ColdOp, SwitchTable, VmOp};
use crate::compile;

fn eval_ast(source: &str) -> Result<String, String> {
    let mut engine = Engine::new();
    engine
        .eval_value(source)
        .map(|v| v.to_string())
        .map_err(|e| e.to_string())
}

fn eval_vm(source: &str) -> Result<String, String> {
    let module = compile(source).map_err(|e| e.to_string())?;
    let linked = module.link_standard().map_err(|e| e.to_string())?;
    let mut instance = linked.instantiate().map_err(|e| e.to_string())?;
    instance
        .execute_value()
        .map(|v| v.to_string())
        .map_err(|e| e.to_string())
}

fn assert_parity(source: &str) -> Result<String, String> {
    let ast = eval_ast(source);
    let vm = eval_vm(source);
    match (&ast, &vm) {
        (Ok(a), Ok(b)) => assert_eq!(a, b, "AST vs VM value mismatch for:\n{source}"),
        (Err(_), Err(_)) => {}
        _ => panic!("AST vs VM outcome mismatch:\nAST: {ast:?}\nVM:  {vm:?}\nsource:\n{source}"),
    }
    vm
}

#[test]
fn vm_op_is_exactly_16_bytes() {
    assert_eq!(std::mem::size_of::<VmOp>(), 16);
}

#[test]
fn modular_loop_fuses_superinstructions_and_compacts_all_nops() {
    let source = r#"
        pub fn run(n: i32) -> i32 {
            let mut acc = 1;
            let mut i = 0;
            while i < n {
                acc = (acc * 17 + 31 + i) % 1000003;
                i = i + 1;
            }
            acc
        }
        run(200)
    "#;
    let module = compile(source).unwrap();
    let linked = module.link_standard().unwrap();
    let handle = linked.function_handle("run").unwrap();
    let compiled = &linked.inner.compiled_functions[handle.function];

    assert!(
        compiled.ops.iter().all(|op| !matches!(op, VmOp::Nop)),
        "Nop compaction must eliminate all Nops"
    );
    assert!(
        compiled
            .ops
            .iter()
            .any(|op| matches!(op, VmOp::BranchLtI32 { .. })),
        "while i < n should fuse into BranchLtI32; ops = {:?}",
        compiled.ops
    );
    assert!(
        compiled
            .ops
            .iter()
            .any(|op| matches!(op, VmOp::MulI32Imm { imm: 17, .. })),
        "acc * 17 should fuse into MulI32Imm; ops = {:?}",
        compiled.ops
    );
    assert!(
        compiled
            .ops
            .iter()
            .any(|op| matches!(op, VmOp::AddI32Imm { imm: 1, .. })),
        "i = i + 1 should fuse into AddI32Imm; ops = {:?}",
        compiled.ops
    );
    assert!(
        compiled
            .ops
            .iter()
            .any(|op| matches!(op, VmOp::RemI32Imm { imm: 1000003, .. })),
        "% 1000003 should fuse into RemI32Imm; ops = {:?}",
        compiled.ops
    );
    assert_eq!(compiled.straight_line_steps.len(), compiled.ops.len());
    assert!(compiled.straight_line_steps.iter().all(|&s| s >= 1));

    let res = assert_parity(source).unwrap();
    assert_ne!(res, "()");
}

#[test]
fn recursive_fib_fuses_branch_le_imm_and_sub_imm() {
    let source = r#"
        pub fn fib(n: i32) -> i32 {
            if n <= 1 {
                n
            } else {
                fib(n - 1) + fib(n - 2)
            }
        }
        fib(12)
    "#;
    let module = compile(source).unwrap();
    let linked = module.link_standard().unwrap();
    let handle = linked.function_handle("fib").unwrap();
    let compiled = &linked.inner.compiled_functions[handle.function];

    assert!(compiled.ops.iter().all(|op| !matches!(op, VmOp::Nop)));
    assert!(
        compiled
            .ops
            .iter()
            .any(|op| matches!(op, VmOp::BranchLeI32Imm { imm: 1, .. })),
        "if n <= 1 should fuse into BranchLeI32Imm; ops = {:?}",
        compiled.ops
    );
    assert!(
        compiled
            .ops
            .iter()
            .any(|op| matches!(op, VmOp::SubI32Imm { imm: 1, .. })),
        "n - 1 should fuse into SubI32Imm; ops = {:?}",
        compiled.ops
    );
    assert!(
        compiled
            .ops
            .iter()
            .any(|op| matches!(op, VmOp::SubI32Imm { imm: 2, .. })),
        "n - 2 should fuse into SubI32Imm; ops = {:?}",
        compiled.ops
    );
    assert_eq!(assert_parity(source).unwrap(), "144");
}

#[test]
fn copy_and_non_copy_struct_field_accesses_fold_and_preserve_move_checks() {
    let copy_source = r#"
        struct Vec2 { x: f64, y: f64 }
        impl Copy for Vec2 {}
        impl Clone for Vec2 {
            fn clone(&self) -> Self { Vec2 { x: self.x, y: self.y } }
        }
        pub fn step(n: i32) -> f64 {
            let mut v = Vec2 { x: 1.0, y: 2.0 };
            let mut i = 0;
            while i < n {
                v.x = v.x + v.y;
                v.y = v.y * 1.0001;
                i = i + 1;
            }
            v.x + v.y
        }
        step(50)
    "#;
    let module = compile(copy_source).unwrap();
    let linked = module.link_standard().unwrap();
    let handle = linked.function_handle("step").unwrap();
    let compiled = &linked.inner.compiled_functions[handle.function];

    assert!(
        compiled
            .cold_ops
            .iter()
            .all(|cold| !matches!(cold, ColdOp::TakePlace { .. } | ColdOp::StorePlace { .. })),
        "Copy struct static field ops should fold out of ColdOp; cold_ops = {:?}",
        compiled.cold_ops
    );
    assert!(
        compiled
            .ops
            .iter()
            .any(|op| matches!(op, VmOp::AddF64 { .. }))
            && compiled
                .ops
                .iter()
                .any(|op| matches!(op, VmOp::MulF64 { .. })),
        "f64 arithmetic should lower to inline AddF64/MulF64 ops"
    );
    assert_ne!(assert_parity(copy_source).unwrap(), "()");

    let non_copy_source = r#"
        struct Point { x: i32, y: i32 }
        pub fn run(n: i32) -> i32 {
            let mut p = Point { x: 0, y: 1 };
            let mut i = 0;
            while i < n {
                p = Point { x: p.x + p.y, y: p.y };
                i = i + 1;
            }
            p.x
        }
        run(50)
    "#;
    let module2 = compile(non_copy_source).unwrap();
    let linked2 = module2.link_standard().unwrap();
    let handle2 = linked2.function_handle("run").unwrap();
    let compiled2 = &linked2.inner.compiled_functions[handle2.function];
    assert!(
        compiled2
            .ops
            .iter()
            .any(|op| matches!(op, VmOp::LoadFieldChecked4 { .. })),
        "non-Copy struct Copy field read should fold into LoadFieldChecked4"
    );
    assert_eq!(assert_parity(non_copy_source).unwrap(), "50");
}

#[test]
fn float_nan_div_zero_and_integer_overflow_preserve_exact_parity() {
    // NaN comparison in fused BranchLtF64 / BranchLtF32 must take false path.
    assert_eq!(
        assert_parity(
            r#"
            let nan64 = f64::NAN;
            let mut entered = 0;
            while nan64 < 1.0 {
                entered = entered + 1;
                break;
            }
            let nan32 = f32::NAN;
            while nan32 < 1.0_f32 {
                entered = entered + 10;
                break;
            }
            entered
            "#,
        )
        .unwrap(),
        "0"
    );

    // Float division by zero must still fail with "division by zero".
    for src in [
        "let a = 1.0; let b = 0.0; a / b",
        "let a = 1.0_f32; let b = 0.0_f32; a / b",
    ] {
        let vm_err = eval_vm(src).unwrap_err();
        assert!(vm_err.contains("division by zero"), "unexpected: {vm_err}");
        let _ = assert_parity(src);
    }

    // Integer overflow and remainder by 0 / i32::MIN % -1 must preserve errors.
    for (src, expected_msg) in [
        ("let a = i32::MAX; a + 1", "integer overflow"),
        ("let a = i32::MIN; a - 1", "integer overflow"),
        ("let a = i32::MIN; a * -1", "integer overflow"),
        ("let a = i32::MIN; a % -1", "integer overflow"),
        ("let a = 10; a % 0", "division by zero"),
        ("let a = usize::MAX; a + 1_usize", "integer overflow"),
    ] {
        let vm_err = eval_vm(src).unwrap_err();
        assert!(vm_err.contains(expected_msg), "unexpected: {vm_err}");
        let _ = assert_parity(src);
    }
}

#[test]
fn aliasing_borrows_and_basic_block_step_limits_stay_sound() {
    // Self-updates, swaps, and mutations through `&mut` must never read stale forwarded values.
    assert_eq!(
        assert_parity(
            r#"
            fn bump(r: &mut i32) {
                *r = *r + 10;
            }
            let mut a = 3;
            let mut b = 7;
            a = a + a;
            let tmp = a;
            a = b;
            b = tmp;
            let before = a;
            bump(&mut a);
            let after = a;
            before * 100 + after * 10 + b
            "#,
        )
        .unwrap(),
        "876"
    );

    // Basic-block step accounting must still enforce max_steps tightly.
    let loop_src = r#"
        let mut i = 0;
        while i < 1000 {
            i = i + 1;
        }
        i
    "#;
    let module = compile(loop_src).unwrap();
    let linked = module.link_standard().unwrap();
    let mut instance = linked
        .instantiate_with_limits(ExecutionLimits::new(50, 64))
        .unwrap();
    let err = instance.execute_value().unwrap_err();
    assert!(
        err.message.contains("step limit"),
        "expected step limit error, got: {err}"
    );
}

#[test]
fn trivial_copy_calls_use_fast_call_and_inline_returns_and_enforce_limits() {
    let source = r#"
        pub fn fib(n: i32) -> i32 {
            if n <= 1 {
                n
            } else {
                fib(n - 1) + fib(n - 2)
            }
        }
        pub fn scale(x: f64, y: f64) -> f64 {
            x * y + 1.5
        }
        pub fn noop(x: i32) {
            let _ = x + 1;
        }
        pub fn run(n: i32) -> f64 {
            noop(n);
            let _ = fib(n);
            scale(55.0, 2.0)
        }
        run(10)
    "#;
    let module = compile(source).unwrap();
    let linked = module.link_standard().unwrap();

    let fib_h = linked.function_handle("fib").unwrap();
    let fib_compiled = &linked.inner.compiled_functions[fib_h.function];
    assert!(
        fib_compiled
            .ops
            .iter()
            .any(|op| matches!(op, VmOp::CallDirectFast { .. })),
        "fib should use CallDirectFast; ops = {:?}",
        fib_compiled.ops
    );
    assert!(
        fib_compiled
            .ops
            .iter()
            .any(|op| matches!(op, VmOp::ReturnCopy4 { .. })),
        "fib should use ReturnCopy4; ops = {:?}",
        fib_compiled.ops
    );

    let scale_h = linked.function_handle("scale").unwrap();
    let scale_compiled = &linked.inner.compiled_functions[scale_h.function];
    assert!(
        scale_compiled
            .ops
            .iter()
            .any(|op| matches!(op, VmOp::ReturnCopy8 { .. })),
        "scale should use ReturnCopy8; ops = {:?}",
        scale_compiled.ops
    );

    let noop_h = linked.function_handle("noop").unwrap();
    let noop_compiled = &linked.inner.compiled_functions[noop_h.function];
    assert!(
        noop_compiled
            .ops
            .iter()
            .any(|op| matches!(op, VmOp::ReturnUnit)),
        "noop should use ReturnUnit; ops = {:?}",
        noop_compiled.ops
    );

    // Confirm deep recursion still enforces max_call_depth on CallDirectFast!
    let mut limited = linked
        .instantiate_with_limits(ExecutionLimits::new(1_000_000, 5))
        .unwrap();
    let depth_err = limited.execute_value().unwrap_err();
    assert!(
        depth_err.message.contains("frame limit"),
        "expected call depth error, got: {depth_err}"
    );

    assert_eq!(assert_parity(source).unwrap(), "111.5");
}

#[test]
fn closures_use_zero_rc_capture_ops_and_inline_and_heap_capture_cells() {
    let source = r#"
        struct Big { a: i64, b: i64, c: i64 }
        fn make_acc(init: i32, init_f: f64) -> fn(i32) -> i64 {
            let mut sum = init;
            let mut acc = init_f;
            let mut big = Big { a: 1_i64, b: 2_i64, c: 3_i64 };
            fn step(delta: i32) -> i64 {
                sum = sum + delta;
                acc = acc + 0.5;
                big.a = big.a + 1_i64;
                if acc > 0.0 {
                    (sum as i64) + big.a
                } else {
                    0_i64
                }
            }
            step
        }
        pub fn run() -> i64 {
            let mut f = make_acc(10, 1.0);
            let a = f(2);
            let b = f(3);
            a + b
        }
        run()
    "#;
    let module = compile(source).unwrap();
    let linked = module.link_standard().unwrap();
    let has_capture4 = linked.inner.compiled_functions.iter().any(|c| {
        c.ops
            .iter()
            .any(|op| matches!(op, VmOp::LoadCapture4 { .. }))
            && c.ops
                .iter()
                .any(|op| matches!(op, VmOp::StoreCapture4 { .. }))
    });
    let has_capture8 = linked.inner.compiled_functions.iter().any(|c| {
        c.ops
            .iter()
            .any(|op| matches!(op, VmOp::LoadCapture8 { .. }))
            && c.ops
                .iter()
                .any(|op| matches!(op, VmOp::StoreCapture8 { .. }))
    });
    assert!(
        has_capture4,
        "expected LoadCapture4/StoreCapture4 in closure"
    );
    assert!(
        has_capture8,
        "expected LoadCapture8/StoreCapture8 in closure"
    );
    assert_parity(source).unwrap();
}

#[test]
fn enum_match_uses_dense_switch_table_and_preserves_parity() {
    let source = r#"
        enum Action { Add(i32), Sub(i32), Mul(i32), Reset }
        pub fn eval_actions(n: i32) -> i32 {
            let mut acc = 1;
            let mut i = 0;
            while i < n {
                let act = if i % 4 == 0 {
                    Action::Add(3)
                } else if i % 4 == 1 {
                    Action::Mul(2)
                } else if i % 4 == 2 {
                    Action::Sub(1)
                } else {
                    Action::Reset
                };
                acc = match act {
                    Action::Add(v) => acc + v,
                    Action::Sub(v) => acc - v,
                    Action::Mul(v) => acc * v,
                    Action::Reset => 1,
                };
                i = i + 1;
            }
            acc
        }
        eval_actions(25)
    "#;
    let module = compile(source).unwrap();
    let linked = module.link_standard().unwrap();
    let handle = linked.function_handle("eval_actions").unwrap();
    let compiled = &linked.inner.compiled_functions[handle.function];
    assert!(
        compiled
            .switch_tables
            .iter()
            .any(|t| matches!(t, SwitchTable::Dense(_))),
        "enum match should compile to O(1) SwitchTable::Dense"
    );
    assert_parity(source).unwrap();
}

#[test]
fn integer_range_for_loops_inline_without_cursors_and_match_boundaries() {
    let source = r#"
        pub fn sum_range(limit: i32) -> i32 {
            let mut total = 0;
            for v in 1..limit {
                total = total + v;
            }
            total
        }
        pub fn edge_cases() -> i32 {
            let mut count = 0;
            // Near i32::MAX without overflow
            for x in (i32::MAX - 2)..i32::MAX {
                let _ = x;
                count = count + 1;
            }
            // Empty at i32::MAX
            for x in i32::MAX..i32::MAX {
                let _ = x;
                count = count + 100;
            }
            // Reversed empty range
            for x in 5..2 {
                let _ = x;
                count = count + 1000;
            }
            // Unsigned u8 near MAX
            for b in 253_u8..255_u8 {
                let _ = b;
                count = count + 10;
            }
            // continue and break
            let mut found = 0;
            for i in 0..10 {
                if i % 2 == 0 {
                    continue;
                }
                if i == 7 {
                    found = i * 10;
                    break;
                }
            }
            // Captured loop variable
            let mut fns: Vec<fn() -> i32> = Vec::new();
            for k in 1..4 {
                fn get() -> i32 { k }
                fns.push(get);
            }
            let mut cap_sum = 0;
            for f in fns {
                cap_sum = cap_sum + f();
            }
            count + found + cap_sum
        }
        sum_range(10) + edge_cases()
    "#;
    let module = compile(source).unwrap();
    let linked = module.link_standard().unwrap();
    let sum_h = linked.function_handle("sum_range").unwrap();
    let sum_compiled = &linked.inner.compiled_functions[sum_h.function];
    assert!(
        sum_compiled
            .ops
            .iter()
            .all(|op| !matches!(op, VmOp::IteratorNext { .. })),
        "for v in 1..limit should inline without IteratorNext; ops = {:?}",
        sum_compiled.ops
    );
    assert!(
        sum_compiled
            .cold_ops
            .iter()
            .all(|op| !matches!(op, ColdOp::BuildRange { .. } | ColdOp::IntoIterator { .. })),
        "for v in 1..limit should not emit BuildRange or IntoIterator"
    );
    assert_eq!(assert_parity(source).unwrap(), "143");
}

#[test]
fn sso_string_and_folded_hash_preserve_semantics_and_insertion_order() {
    let source = r#"
        pub fn run() -> string {
            // Inline (<= 23B) and heap (> 23B) strings + promotion via push/push_str
            let mut s = string::from("abc");
            let r_short: &str = &s;
            let short_len = r_short.len();
            s.push_str("_1234567890123456789"); // 23 bytes (exact inline cap)
            let cap_len = s.as_str().len();
            s.push('!'); // promotes to 24 bytes (heap)
            let heap_len = s.as_str().len();
            let cloned_heap = s.clone();
            s.clear();
            s.push_str("reused");
            let cloned_reused = s.clone();

            // Helper operations across inline and heap thresholds
            let lo = "Hello_SSO".to_lowercase();
            let hi = "world".to_uppercase();
            let rep_in = "ab".repeat(4usize);
            let rep_heap = "xyz_".repeat(8usize);
            let joined = string::from("pre_") + &lo + "_" + &hi;

            // HashMap<string, i32> with short + long keys and &str lookups
            let mut hm: HashMap<string, i32> = HashMap::new();
            hm.insert("k_short_01".to_string(), 10);
            hm.insert("k_very_long_heap_backed_key_0001".to_string(), 20);
            hm.insert("k_short_02".to_string(), 30);
            hm.insert("k_short_01".to_string(), 15);
            let mut order = string::new();
            for entry in hm {
                let k = entry.0;
                order.push_str(&k);
                order.push(':');
                let v = entry.1;
                if v == 15 { order.push_str("15"); }
                else if v == 20 { order.push_str("20"); }
                else { order.push_str("30"); }
                order.push(',');
            }

            // BTreeMap<string, i32> with short + long keys
            let mut bm: BTreeMap<string, i32> = BTreeMap::new();
            bm.insert("zeta_short".to_string(), 1);
            bm.insert("alpha_very_long_heap_key_beyond_23".to_string(), 2);
            bm.insert("mid".to_string(), 3);
            let bm_sum = bm.get_cloned("zeta_short").unwrap_or(0)
                + bm.get_cloned("alpha_very_long_heap_key_beyond_23").unwrap_or(0)
                + bm.get_cloned("mid").unwrap_or(0);

            // Aligned integer keys in HashMap<i64, i32>
            let mut im: HashMap<i64, i32> = HashMap::new();
            let mut i: i64 = 0i64;
            while i < 64i64 {
                im.insert(i * 8i64, 1);
                i = i + 1i64;
            }
            let mut im_sum = 0;
            let mut j: i64 = 0i64;
            while j < 64i64 {
                let k = j * 8i64;
                im_sum = im_sum + im.get_cloned(&k).unwrap_or(0);
                j = j + 1i64;
            }

            // Borrowing inline & heap strings from a Vec
            let mut vec: Vec<string> = Vec::new();
            vec.push("inline_elem".to_string());
            vec.push("heap_backed_element_string_over_23_bytes".to_string());
            let mut v_len: usize = 0usize;
            for item in vec.iter() {
                v_len = v_len + item.len();
            }

            format!(
                "{}/{}/{}/{}/{}/{}/{}/{}/{}/{}/{}/{}",
                short_len,
                cap_len,
                heap_len,
                cloned_heap.as_str(),
                cloned_reused.as_str(),
                joined.as_str(),
                rep_in.as_str(),
                rep_heap.len(),
                order.as_str(),
                bm_sum,
                im_sum,
                v_len
            )
        }
        run()
    "#;
    assert_parity(source).unwrap();

    // Also verify TypedFn<String, String> round-trip for both short and long strings.
    let typed_src = r#"
        pub fn echo_append(s: string) -> string {
            s + "_ok"
        }
    "#;
    let module = compile(typed_src).unwrap();
    let linked = module.link_standard().unwrap();
    let func = linked.typed_fn::<(String,), String>("echo_append").unwrap();
    let mut inst = linked.instantiate().unwrap();
    assert_eq!(func.call(&mut inst, ("".to_owned(),)).unwrap(), "_ok");
    assert_eq!(
        func.call(&mut inst, ("short".to_owned(),)).unwrap(),
        "short_ok"
    );
    let long = "x".repeat(40);
    assert_eq!(
        func.call(&mut inst, (long.clone(),)).unwrap(),
        format!("{long}_ok")
    );
}

#[test]
fn fast_closure_in_place_call_and_return_fuses_callee_local_and_store_load_capture() {
    let source = r#"
        fn make_acc(bias: i32) -> fn(i32) -> i32 {
            let mut total = bias;
            fn step(delta: i32) -> i32 {
                total = (total + delta) % 1000003;
                total
            }
            step
        }
        pub fn run(count: i32) -> i32 {
            let step = make_acc(7);
            let mut i = 0;
            let mut last = 0;
            while i < count {
                last = step((i % 97) + 1);
                i = i + 1;
            }
            last
        }
        run(50)
    "#;
    let module = compile(source).unwrap();
    let linked = module.link_standard().unwrap();
    let run_h = linked.function_handle("run").unwrap();
    let run_compiled = &linked.inner.compiled_functions[run_h.function];
    assert!(
        run_compiled
            .call_values
            .iter()
            .any(|c| c.callee_local != u32::MAX),
        "expected CallValue to fuse TakeLocal(Callable) into callee_local"
    );

    let step_idx = linked
        .inner
        .module
        .functions
        .iter()
        .position(|f| f.name.contains("step"))
        .expect("step closure present");
    let step_compiled = &linked.inner.compiled_functions[step_idx];
    assert!(
        step_compiled
            .ops
            .iter()
            .any(|op| matches!(op, VmOp::ReturnFastDrop4 { .. })),
        "expected ReturnFastDrop4 in fast closure; ops = {:?}",
        step_compiled.ops
    );
    let load_cap_count = step_compiled
        .ops
        .iter()
        .filter(|op| matches!(op, VmOp::LoadCapture4 { .. }))
        .count();
    assert_eq!(
        load_cap_count, 1,
        "StoreCapture4 -> LoadCapture4 forwarding should eliminate redundant reload; ops = {:?}",
        step_compiled.ops
    );
    assert_parity(source).unwrap();

    // Verify FnOnce closures fused with callee_local still consume the local and reject reuse.
    let once_src = r#"
        pub fn run() -> string {
            let s = string::from("once");
            fn take() -> string { s }
            let a = take();
            let b = take();
            a + &b
        }
        run()
    "#;
    let err = compile(once_src)
        .and_then(|m| {
            m.execute()
                .map_err(|e| crate::CompileError::new(e.message, e.span))
        })
        .expect_err("second call to FnOnce closure must fail");
    assert!(
        err.message.contains("moved") || err.message.contains("consumed"),
        "unexpected error: {}",
        err.message
    );
}

#[test]
fn record_borrows_uses_borrow_local_fast_deref_field_and_fast_ref_call() {
    let source = r#"
        struct Counter { value: i32, other: i32 }
        fn increment(counter: &mut Counter, step: &i32) {
            counter.value = counter.value + *step;
        }
        pub fn run(count: i32) -> i32 {
            let mut counter = Counter { value: 0, other: 10 };
            let step = 3;
            let mut i = 0;
            while i < count {
                increment(&mut counter, &step);
                i = i + 1;
            }
            // Exercise sibling-field borrow fallback path on StoreDerefFieldCopy4
            let r_other = &counter.other;
            let r_val = &mut counter.value;
            *r_val = *r_val + *r_other;
            counter.value
        }
        run(20)
    "#;
    let module = compile(source).unwrap();
    let linked = module.link_standard().unwrap();
    let run_h = linked.function_handle("run").unwrap();
    let run_compiled = &linked.inner.compiled_functions[run_h.function];
    assert!(
        run_compiled
            .ops
            .iter()
            .any(|op| matches!(op, VmOp::BorrowLocalFast { .. })),
        "expected BorrowLocalFast in run; ops = {:?}",
        run_compiled.ops
    );
    assert!(
        run_compiled
            .ops
            .iter()
            .any(|op| matches!(op, VmOp::CallDirectFast { .. })),
        "expected CallDirectFast for fast ref-param function `increment`; ops = {:?}",
        run_compiled.ops
    );

    let inc_idx = linked
        .inner
        .module
        .functions
        .iter()
        .position(|f| f.name.ends_with("increment"))
        .expect("increment function present");
    let inc_compiled = &linked.inner.compiled_functions[inc_idx];
    assert!(
        inc_compiled
            .ops
            .iter()
            .any(|op| matches!(op, VmOp::DerefFieldCopy4 { .. })),
        "expected DerefFieldCopy4 in increment; ops = {:?}",
        inc_compiled.ops
    );
    assert!(
        inc_compiled
            .ops
            .iter()
            .any(|op| matches!(op, VmOp::StoreDerefFieldCopy4 { .. })),
        "expected StoreDerefFieldCopy4 in increment; ops = {:?}",
        inc_compiled.ops
    );
    assert!(
        inc_compiled
            .ops
            .iter()
            .any(|op| matches!(op, VmOp::ReturnFastDropUnit)),
        "expected ReturnFastDropUnit in increment; ops = {:?}",
        inc_compiled.ops
    );
    assert!(
        inc_compiled
            .ops
            .iter()
            .all(|op| !matches!(op, VmOp::Cold { .. })),
        "expected zero Cold ops in increment; ops = {:?}",
        inc_compiled.ops
    );
    assert_eq!(assert_parity(source).unwrap(), "70");
}

#[test]
fn match_uses_link_time_read_tag_zero_borrow_read_ref_field_branch_eq_imm_and_construct_enum1() {
    let source = r#"
        #[derive(Clone, Copy)]
        enum Event { Empty, Pair(i32, i32) }
        enum Node { Leaf(i32), Branch(Vec<Node>) }

        pub fn probe_variants(count: i32) -> i32 {
            let events: [Option<Event>; 4] = [
                Some(Event::Empty),
                Some(Event::Pair(0, 99)),
                Some(Event::Pair(7, 3)),
                None,
            ];
            let mut total = 0;
            let mut i = 0;
            while i < count {
                let ev = events[(i as usize) % 4usize];
                total = total + match &ev {
                    Some(Event::Empty) => 1,
                    Some(Event::Pair(0, _)) => 2,
                    Some(Event::Pair(_, amount)) => *amount,
                    None => 5,
                };
                i = i + 1;
            }
            total
        }

        pub fn probe_result(r: Result<i32, i32>) -> i32 {
            let a = match &r {
                Ok(v) => *v,
                Err(e) => -*e,
            };
            let b = match r {
                Ok(v) => v * 2,
                Err(e) => e,
            };
            a + b
        }

        pub fn build_leaf(v: i32) -> Node {
            Node::Leaf(v + 1)
        }

        pub fn sum_node(node: &Node) -> i32 {
            match node {
                Node::Leaf(v) => *v,
                Node::Branch(children) => {
                    let mut s = 0;
                    for c in children.iter() {
                        s = s + sum_node(c);
                    }
                    s
                }
            }
        }

        let n = build_leaf(41);
        probe_variants(12) + probe_result(Ok(10)) + probe_result(Err(4)) + sum_node(&n)
    "#;

    let module = compile(source).unwrap();
    let linked = module.link_standard().unwrap();

    let pv_h = linked.function_handle("probe_variants").unwrap();
    let pv_ops = &linked.inner.compiled_functions[pv_h.function].ops;
    assert!(
        pv_ops
            .iter()
            .any(|op| matches!(op, VmOp::ReadTagRefSum { .. })),
        "expected ReadTagRefSum in probe_variants; ops = {:?}",
        pv_ops
    );
    assert!(
        pv_ops
            .iter()
            .any(|op| matches!(op, VmOp::ReadTagRefU32 { .. })),
        "expected ReadTagRefU32 in probe_variants; ops = {:?}",
        pv_ops
    );
    assert!(
        pv_ops
            .iter()
            .any(|op| matches!(op, VmOp::ReadRefField4 { .. })),
        "expected ReadRefField4 in probe_variants; ops = {:?}",
        pv_ops
    );
    assert!(
        pv_ops.iter().any(|op| matches!(
            op,
            VmOp::BranchEqI32Imm { .. } | VmOp::BranchNeI32Imm { .. }
        )),
        "expected BranchEqI32Imm/BranchNeI32Imm in probe_variants; ops = {:?}",
        pv_ops
    );

    let pr_h = linked.function_handle("probe_result").unwrap();
    let pr_ops = &linked.inner.compiled_functions[pr_h.function].ops;
    assert!(
        pr_ops
            .iter()
            .any(|op| matches!(op, VmOp::ReadTagRefSum { .. })),
        "expected ReadTagRefSum in probe_result; ops = {:?}",
        pr_ops
    );

    let bl_h = linked.function_handle("build_leaf").unwrap();
    let bl_ops = &linked.inner.compiled_functions[bl_h.function].ops;
    assert!(
        bl_ops
            .iter()
            .any(|op| matches!(op, VmOp::ConstructEnum1 { .. })),
        "expected ConstructEnum1 in build_leaf; ops = {:?}",
        bl_ops
    );

    let sn_h = linked.function_handle("sum_node").unwrap();
    let sn_ops = &linked.inner.compiled_functions[sn_h.function].ops;
    assert!(
        sn_ops
            .iter()
            .any(|op| matches!(op, VmOp::ReadTagRefU32 { .. })),
        "expected ReadTagRefU32 in sum_node; ops = {:?}",
        sn_ops
    );
    assert!(
        sn_ops
            .iter()
            .any(|op| matches!(op, VmOp::ReadRefField4 { .. })),
        "expected ReadRefField4 in sum_node; ops = {:?}",
        sn_ops
    );

    assert_parity(source).unwrap();
}

#[test]
fn collections_use_leaf_direct_borrows_hot_ops_monomorphized_maps_and_borrowless_vec_reads() {
    let source = r#"
        #[derive(Clone, Copy)]
        struct Pair { a: i32, b: i64 }

        pub fn map_and_seq_hot(n: i32) -> string {
            let keys: [&str; 4] = ["alpha", "beta", "gamma", "delta"];
            let mut hm_str: HashMap<string, i32> = HashMap::new();
            let mut hm_i32: HashMap<i32, i32> = HashMap::new();
            let mut bm_i32: BTreeMap<i32, i32> = BTreeMap::new();
            let mut bm_str: BTreeMap<string, i64> = BTreeMap::new();
            let mut bs: BTreeSet<i32> = BTreeSet::new();
            let mut v4: Vec<i32> = Vec::new();
            let mut v8: Vec<i64> = Vec::new();
            let mut vp: Vec<Pair> = Vec::new();
            let mut dq: VecDeque<i32> = VecDeque::new();
            let mut hp: BinaryHeap<i32> = BinaryHeap::new();

            let mut i = 0;
            let mut slot: usize = 0usize;
            let mut str_len_sum: usize = 0usize;
            while i < n {
                let k = keys[slot];
                str_len_sum = str_len_sum + k.len();

                let p1 = hm_str.get_cloned(k).unwrap_or(0);
                hm_str.insert(k.to_string(), p1 + 1);

                let ki = (i * 7 + 3) % 16;
                let p2 = hm_i32.get_cloned(&ki).unwrap_or(0);
                hm_i32.insert(ki, p2 + 1);

                let p3 = bm_i32.get_cloned(&ki).unwrap_or(0);
                bm_i32.insert(ki, p3 + 2);

                let p4 = bm_str.get_cloned(k).unwrap_or(0i64);
                bm_str.insert(k.to_string(), p4 + 3i64);

                if bs.contains(&ki) {
                    bs.remove(&ki);
                } else {
                    bs.insert(ki);
                }

                v4.push(i + 1);
                v8.push((i as i64) * 2i64);
                vp.push(Pair { a: i, b: (i as i64) * 3i64 });
                dq.push_back(i % 13);
                if dq.len() > 8usize {
                    let _ = dq.pop_front().unwrap_or(0);
                }
                hp.push((i * 11 + 5) % 29);
                if hp.len() > 8usize {
                    let _ = hp.pop().unwrap_or(0);
                }

                slot = (slot + 1usize) % 4usize;
                i = i + 1;
            }

            // Exercise VecGet4, VecGet8, borrowless (&vec)[i], and vec[i].field reads
            let v4_ref = &v4;
            let mut acc: i64 = 0i64;
            let mut idx: usize = 0usize;
            while idx < v4.len() {
                acc = acc + (v4[idx] as i64) + v8[idx] + ((*v4_ref)[idx] as i64) + (vp[idx].a as i64) + vp[idx].b;
                idx = idx + 1usize;
            }

            // Exercise multi-chunk (>128) BTreeMap binary search path as well
            let mut big_bm: BTreeMap<i32, i32> = BTreeMap::new();
            let mut j = 0;
            while j < 160 {
                big_bm.insert(j * 3, j);
                j = j + 1;
            }
            let probe_lo = 12;
            let probe_hi = 450;
            let key3 = 3;
            acc = acc
                + (big_bm.get_cloned(&probe_lo).unwrap_or(-1) as i64)
                + (big_bm.get_cloned(&probe_hi).unwrap_or(-1) as i64)
                + (hm_str.get_cloned("alpha").unwrap_or(0) as i64)
                + (bm_str.get_cloned("delta").unwrap_or(0i64))
                + (hm_i32.remove(&key3).unwrap_or(0) as i64)
                + (bm_i32.remove(&key3).unwrap_or(0) as i64)
                + (dq.pop_front().unwrap_or(0) as i64)
                + (hp.pop().unwrap_or(0) as i64);
            format!("{}/{}/{}", acc, str_len_sum, bs.len())
        }

        map_and_seq_hot(40)
    "#;

    let module = compile(source).unwrap();
    let linked = module.link_standard().unwrap();
    let h = linked.function_handle("map_and_seq_hot").unwrap();
    let compiled = &linked.inner.compiled_functions[h.function];

    assert!(
        compiled
            .ops
            .iter()
            .any(|op| matches!(op, VmOp::RemUsizeImm { imm: 4, .. })),
        "expected RemUsizeImm in map_and_seq_hot; ops = {:?}",
        compiled.ops
    );
    assert!(
        compiled
            .ops
            .iter()
            .any(|op| matches!(op, VmOp::StrSliceLen { .. })),
        "expected StrSliceLen in map_and_seq_hot; ops = {:?}",
        compiled.ops
    );
    assert!(
        compiled
            .ops
            .iter()
            .any(|op| matches!(op, VmOp::OptionUnwrapOr4 { .. })),
        "expected OptionUnwrapOr4 in map_and_seq_hot; ops = {:?}",
        compiled.ops
    );
    assert!(
        compiled
            .ops
            .iter()
            .any(|op| matches!(op, VmOp::OptionUnwrapOr8 { .. })),
        "expected OptionUnwrapOr8 in map_and_seq_hot; ops = {:?}",
        compiled.ops
    );
    assert!(
        compiled
            .ops
            .iter()
            .any(|op| matches!(op, VmOp::VecGet4 { .. })),
        "expected VecGet4 in map_and_seq_hot; ops = {:?}",
        compiled.ops
    );
    assert!(
        compiled
            .ops
            .iter()
            .any(|op| matches!(op, VmOp::VecGet8 { .. })),
        "expected VecGet8 in map_and_seq_hot; ops = {:?}",
        compiled.ops
    );
    assert!(
        compiled
            .raw_native_calls
            .iter()
            .any(|c| c.is_leaf && c.direct_arg0.is_some()),
        "expected leaf CallNativeRaw with fused direct_arg0"
    );
    assert!(
        compiled
            .raw_native_calls
            .iter()
            .any(|c| c.is_leaf && c.direct_arg0.is_some() && c.direct_arg1.is_some()),
        "expected leaf CallNativeRaw with fused direct_arg0 and direct_arg1"
    );

    assert_parity(source).unwrap();
}

#[test]
fn inline_cursors_elide_into_iter_fuse_next_and_str_ref_len_with_full_parity() {
    let source = r#"
        struct Countdown { cur: i32 }
        impl Iterator for Countdown {
            type Item = i32;
            fn next(&mut self) -> Option<i32> {
                if self.cur <= 0 {
                    None
                } else {
                    let v = self.cur;
                    self.cur = self.cur - 1;
                    Some(v)
                }
            }
        }

        pub fn split_for_len(rounds: i32) -> usize {
            let text = "alpha,beta,gamma,delta,epsilon";
            let mut total = 0usize;
            let mut i = 0;
            while i < rounds {
                for part in text.split(",") {
                    total = total + part.len();
                }
                i = i + 1;
            }
            total
        }

        pub fn split_next_len(rounds: i32) -> usize {
            let text = "alpha,beta,gamma,delta,epsilon";
            let mut total = 0usize;
            let mut i = 0;
            while i < rounds {
                let mut parts = text.split(",");
                loop {
                    match parts.next() {
                        Some(part) => { total = total + part.len(); },
                        None => { break; },
                    }
                }
                i = i + 1;
            }
            total
        }

        pub fn all_cursors() -> string {
            let s = "a,b,c";
            let mut c_empty = 0usize;
            for p in "ab".split("") {
                c_empty = c_empty + 1usize + p.len();
            }
            let mut c_multi = 0usize;
            for p in "one::two::three".split("::") {
                c_multi = c_multi + p.len();
            }
            let long_sep = "---delimiter_longer_than_23_bytes---";
            let long_text = format!("left{}right{}tail", long_sep, long_sep);
            let mut c_long = 0usize;
            for p in long_text.as_str().split(long_sep) {
                c_long = c_long + p.len();
            }
            let mut c_lines = 0usize;
            for line in "first\r\nsecond\nthird".lines() {
                c_lines = c_lines + line.len();
            }
            let mut c_chars = 0usize;
            for _ in s.chars() {
                c_chars = c_chars + 1usize;
            }
            let mut c_bytes = 0usize;
            for _ in s.bytes() {
                c_bytes = c_bytes + 1usize;
            }
            let mut v: Vec<i32> = Vec::new();
            v.push(10);
            v.push(20);
            v.push(30);
            let mut c_vec = 0;
            for x in v.iter() {
                c_vec = c_vec + *x;
            }
            let mut c_custom = 0;
            for x in Countdown { cur: 4 } {
                c_custom = c_custom + x;
            }
            format!(
                "{}/{}/{}/{}/{}/{}/{}/{}/{}/{}",
                split_for_len(5),
                split_next_len(5),
                c_empty,
                c_multi,
                c_long,
                c_lines,
                c_chars,
                c_bytes,
                c_vec,
                c_custom
            )
        }

        all_cursors()
    "#;

    let module = compile(source).unwrap();
    let linked = module.link_standard().unwrap();

    let fl_h = linked.function_handle("split_for_len").unwrap();
    let fl = &linked.inner.compiled_functions[fl_h.function];
    assert!(
        fl.iter_nexts.iter().all(|d| d.is_cursor),
        "expected IterNextData::is_cursor == true in split_for_len"
    );
    assert!(
        fl.ops
            .iter()
            .all(|op| !matches!(op, VmOp::Cold { idx } if matches!(fl.cold_ops[*idx as usize], ColdOp::IntoIterator { .. }))),
        "expected ColdOp::IntoIterator on VmCursor to be fused directly into CallNativeRaw dst in split_for_len; ops = {:?}",
        fl.ops
    );
    assert!(
        fl.ops
            .iter()
            .any(|op| matches!(op, VmOp::CopyStrRef { dst_bit_clone, .. } if (*dst_bit_clone & 0x8000) == 0)),
        "expected CopyStrRef (move) in split_for_len; ops = {:?}",
        fl.ops
    );
    assert!(
        fl.ops
            .iter()
            .any(|op| matches!(op, VmOp::DropStrRef { .. })),
        "expected DropStrRef in split_for_len; ops = {:?}",
        fl.ops
    );
    assert!(
        fl.ops.iter().any(|op| matches!(
            op,
            VmOp::StrSliceLen { src_bit, .. } if *src_bit != u32::MAX && (*src_bit & 0x8000_0000) != 0
        )),
        "expected fused CloneStrRef + StrSliceLen in split_for_len; ops = {:?}",
        fl.ops
    );

    let nl_h = linked.function_handle("split_next_len").unwrap();
    let nl = &linked.inner.compiled_functions[nl_h.function];
    assert!(
        nl.raw_native_calls
            .iter()
            .any(|c| c.is_leaf && c.direct_arg0.is_some()),
        "expected CursorPlan::Next to be leaf with fused direct_arg0 in split_next_len"
    );

    assert_parity(source).unwrap();
}
