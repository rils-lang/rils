use rils_bytecode::{
    BYTECODE_FORMAT_VERSION, BYTECODE_LANGUAGE_VERSION, BytecodeHost, BytecodeModule, LayoutFlags,
    VmLayoutKind, compile,
};
use rils_execution::{IntegerType, Type};

fn assert_all_backends(source: &str) {
    let expected = rils_runtime::eval_value(source)
        .unwrap_or_else(|error| panic!("interpreter failed: {error}"));
    let compiled = compile(source).unwrap_or_else(|error| panic!("compile failed: {error}"));
    let full_bytes = compiled.to_bytes().expect("serialize full v9 image");
    let stripped_bytes = compiled
        .to_stripped_bytes()
        .expect("serialize stripped v9 image");

    assert_eq!(BYTECODE_FORMAT_VERSION, 9);
    assert_eq!(BYTECODE_LANGUAGE_VERSION, (0, 5, 0));
    assert_eq!(u16::from_le_bytes([full_bytes[8], full_bytes[9]]), 9);
    assert_eq!(
        (
            u16::from_le_bytes([full_bytes[10], full_bytes[11]]),
            u16::from_le_bytes([full_bytes[12], full_bytes[13]]),
            u16::from_le_bytes([full_bytes[14], full_bytes[15]]),
        ),
        (0, 5, 0)
    );

    let full = BytecodeModule::from_bytes(&full_bytes).expect("load full v9 image");
    let stripped = BytecodeModule::from_bytes(&stripped_bytes).expect("load stripped v9 image");

    for (label, image) in [
        ("compiled VM", &compiled),
        ("loaded full VM", &full),
        ("loaded stripped VM", &stripped),
    ] {
        let actual = image
            .execute_value()
            .unwrap_or_else(|error| panic!("{label} failed: {error}"));
        assert_eq!(actual, expected, "{label} diverged from interpreter");

        let linked = image.link_standard().expect("link standard host");
        let mut instance = linked.instantiate().expect("instantiate linked image");
        let instance_actual = instance
            .execute_value()
            .unwrap_or_else(|error| panic!("{label} VmInstance failed: {error}"));
        assert_eq!(
            instance_actual, expected,
            "{label} VmInstance diverged from interpreter"
        );
    }
}

#[test]
fn local_generics_monomorphize_with_exact_captures_and_parity() {
    assert_all_backends(include_str!("fixtures/typed_mir_v9/local_generics.rils"));
}

#[test]
fn block_tail_loop_break_values_agree_across_backends() {
    assert_all_backends(include_str!("fixtures/typed_mir_v9/block_tail_loop.rils"));
}

#[test]
fn typed_numeric_tuple_and_lowered_pattern_ops_agree_across_backends() {
    assert_all_backends(include_str!(
        "fixtures/typed_mir_v9/typed_ops_and_patterns.rils"
    ));
}

#[test]
fn link_time_layout_table_and_frame_plans_match_target_invariants() {
    let source = include_str!("fixtures/typed_mir_v9/layout_and_frame_plans.rils");
    assert_all_backends(source);

    let module = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    let linked = loaded.link(&BytecodeHost::standard()).unwrap();
    let table = linked.layout_table();

    // 1. Primitives & String
    let i32_layout = table.get(table.layout_id(&Type::I32).unwrap());
    assert_eq!(i32_layout.size, 4);
    assert_eq!(i32_layout.align, 4);
    assert_eq!(i32_layout.drop_bits, 0);
    assert!(i32_layout.is_copy() && i32_layout.is_bitwise_copy() && !i32_layout.needs_drop());

    let str_layout = table.get(table.layout_id(&Type::String).unwrap());
    assert_eq!(str_layout.size as usize, std::mem::size_of::<String>());
    assert_eq!(str_layout.align as usize, std::mem::align_of::<String>());
    assert_eq!(str_layout.drop_bits, 1);
    assert!(!str_layout.is_copy() && str_layout.needs_drop() && !str_layout.contains_refs());

    // 2. VmRef (16 bytes, align 8, Copy + NeedsDrop + ContainsRefs, NOT BitwiseCopy)
    let ref_i32_ty = Type::Reference {
        mutable: false,
        inner: Box::new(Type::I32),
    };
    let ref_layout = table.get(table.layout_id(&ref_i32_ty).unwrap());
    assert_eq!(ref_layout.size as usize, std::mem::size_of::<usize>() * 2);
    assert_eq!(ref_layout.align as usize, std::mem::align_of::<usize>());
    assert_eq!(ref_layout.drop_bits, 1);
    assert!(ref_layout.is_copy());
    assert!(!ref_layout.is_bitwise_copy());
    assert!(ref_layout.needs_drop());
    assert!(ref_layout.contains_refs());

    // 3. Copy vs non-Copy user structs (exact Rust Layout::extend offsets)
    let copy_pair = table.get(table.layout_id(&Type::named("CopyPair")).unwrap());
    assert_eq!(copy_pair.size, 16);
    assert_eq!(copy_pair.align, 8);
    assert_eq!(copy_pair.drop_bits, 0);
    assert!(copy_pair.is_copy() && copy_pair.is_bitwise_copy() && !copy_pair.needs_drop());
    let VmLayoutKind::Record { fields, .. } = &copy_pair.kind else {
        panic!("CopyPair must be a Record layout");
    };
    assert_eq!((fields[0].offset, fields[1].offset), (0, 8));

    let owned_pair = table.get(table.layout_id(&Type::named("OwnedPair")).unwrap());
    assert!(!owned_pair.is_copy() && owned_pair.needs_drop());
    // Bit 0 tracks whole-struct liveness while bit 1 tracks `label: string`,
    // keeping `count: i32` readable after a partial move of `label`.
    assert_eq!(owned_pair.drop_bits, 2);

    // 4. Generic struct carrying reference propagates CONTAINS_REFS
    let ref_holder_ty = Type::Named {
        name: "RefHolder".into(),
        arguments: vec![ref_i32_ty.clone()],
    };
    let ref_holder = table.get(table.layout_id(&ref_holder_ty).unwrap());
    assert!(ref_holder.contains_refs());
    assert!(ref_holder.needs_drop());
    assert_eq!(ref_holder.drop_bits, 1);

    // 5. Option & Result layouts match u8/u32 tag + aligned payload
    let opt_i32 = table.get(table.layout_id(&Type::Option(Box::new(Type::I32))).unwrap());
    assert_eq!(opt_i32.size, 8);
    assert_eq!(opt_i32.align, 4);
    assert_eq!(opt_i32.drop_bits, 0);
    assert!(matches!(
        opt_i32.kind,
        VmLayoutKind::Option { item_offset: 4, .. }
    ));

    let opt_ref = table.get(
        table
            .layout_id(&Type::Option(Box::new(ref_i32_ty.clone())))
            .unwrap(),
    );
    assert!(opt_ref.contains_refs() && opt_ref.needs_drop());
    assert_eq!(opt_ref.drop_bits, 1);

    let res = table.get(
        table
            .layout_id(&Type::Result(
                Box::new(Type::Integer(IntegerType::I64)),
                Box::new(Type::String),
            ))
            .unwrap(),
    );
    assert!(matches!(
        res.kind,
        VmLayoutKind::Result {
            payload_offset: 8,
            ..
        }
    ));
    assert_eq!(res.drop_bits, 1);

    // 6. Array drop_bits rules (Copy = 0, len <= 64 = len, len > 64 = 1)
    let copy_arr = table.get(
        table
            .layout_id(&Type::Array {
                element: Box::new(Type::I32),
                length: 4,
            })
            .unwrap(),
    );
    assert_eq!(
        (copy_arr.size, copy_arr.align, copy_arr.drop_bits),
        (16, 4, 0)
    );

    let small_arr = table.get(
        table
            .layout_id(&Type::Array {
                element: Box::new(Type::String),
                length: 3,
            })
            .unwrap(),
    );
    assert_eq!(small_arr.drop_bits, 3);

    let big_arr = table.get(
        table
            .layout_id(&Type::Array {
                element: Box::new(Type::String),
                length: 65,
            })
            .unwrap(),
    );
    assert_eq!(big_arr.drop_bits, 1);

    // 7. User enum layout & recursive Vec/Box trees terminate cleanly
    let shape = table.get(table.layout_id(&Type::named("Shape")).unwrap());
    assert!(matches!(
        shape.kind,
        VmLayoutKind::Variant {
            payload_offset: 8,
            ..
        }
    ));
    assert_eq!(shape.drop_bits, 1);

    let tree = table.get(table.layout_id(&Type::named("Tree")).unwrap());
    assert!(!tree.contains_refs() && tree.needs_drop());
    let vec_tree = table.get(
        table
            .layout_id(&Type::Named {
                name: "Vec".into(),
                arguments: vec![Type::named("Tree")],
            })
            .unwrap(),
    );
    assert!(matches!(vec_tree.kind, VmLayoutKind::VmCollection { .. }));
    assert_eq!(vec_tree.size, 8);
    assert!(!vec_tree.contains_refs());

    let list_node = table.get(table.layout_id(&Type::named("ListNode")).unwrap());
    assert!(!list_node.contains_refs() && list_node.needs_drop());

    // 8. FramePlans: pure Copy leaf, borrowing function, exact-capture closure
    for plan in linked.frame_plans() {
        assert_eq!(plan.total_bytes % 16, 0, "frame must be 16-byte aligned");
        assert_eq!(plan.drop_flags_offset, 0);
    }

    let pure_leaf_handle = linked.function_handle("pure_leaf").unwrap();
    let pure_leaf_plan = linked.frame_plan(pure_leaf_handle).unwrap();
    assert_eq!(pure_leaf_plan.drop_flag_words, 0);
    assert_eq!(pure_leaf_plan.borrow_header_count, 0);
    assert!(pure_leaf_plan.reverse_drop_order.is_empty());
    assert_eq!(pure_leaf_plan.param_slots.len(), 2);

    let borrows_handle = linked.function_handle("borrows").unwrap();
    let borrows_plan = linked.frame_plan(borrows_handle).unwrap();
    assert!(borrows_plan.borrow_header_count >= 1);
    assert_ne!(borrows_plan.local_slots[0].borrow_header_index, u16::MAX);

    let captures_handle = linked.function_handle("captures").unwrap();
    let captures_plan = linked.frame_plan(captures_handle).unwrap();
    // Parameter 0 (`a`) is captured by `add_a`; parameter 1 (`unused`) is NOT captured!
    assert!(captures_plan.local_slots[0].captured);
    assert!(!captures_plan.local_slots[1].captured);
    assert_eq!(captures_plan.local_slots[0].drop_bit_len, 1);
    assert_eq!(captures_plan.local_slots[1].drop_bit_len, 0);
    assert!(
        captures_plan
            .reverse_drop_order
            .iter()
            .any(|entry| entry.local == 0 && entry.captured)
    );
    assert!(!LayoutFlags::empty().contains(LayoutFlags::COPY));
}
