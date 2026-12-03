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
