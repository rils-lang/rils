//! Unit tests for 16-byte `VmOp` layout, link-time superinstruction fusion, static field folding,
//! `Nop` compaction, basic-block step accounting, and AST-interpreter semantic parity.

use rils_execution::ExecutionLimits;
use rils_runtime::Engine;

use super::{ColdOp, VmOp};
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
