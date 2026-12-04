use std::collections::HashMap;
use std::ptr;

use rils::{
    BytecodeHost, BytecodeModule, FromRilsRef, FromRilsSlot, IntoRilsSlot, LayoutId, RawLayoutView,
    RawNativeError, RawSlot, RawVmContext, RilsType, RilsValue, Type, compile,
};
use rils_host_macros::{
    FromRilsRef as DeriveFromRilsRef, FromRilsSlot as DeriveFromRilsSlot,
    IntoRilsSlot as DeriveIntoRilsSlot, RilsType as DeriveRilsType,
};

const FIXTURE: &str = include_str!("fixtures/struct_roundtrip.rils");

// Uses `rils` re-exported derive macros (via `features = ["derive"]`) with reordered fields!
#[derive(Debug, PartialEq, RilsType, IntoRilsSlot, FromRilsSlot, FromRilsRef)]
struct Point {
    y: i32,
    x: i32,
}

#[derive(
    Debug, PartialEq, DeriveRilsType, DeriveIntoRilsSlot, DeriveFromRilsSlot, DeriveFromRilsRef,
)]
#[rils(name = "Empty")]
struct EmptyUnit;

#[derive(Debug, PartialEq, RilsType, IntoRilsSlot, FromRilsSlot, FromRilsRef)]
struct Empty {}

#[derive(Debug, PartialEq, RilsType, IntoRilsSlot, FromRilsSlot, FromRilsRef)]
struct RecordWithKeywords {
    #[rils(rename = "kind")]
    r#type: String,
    count: u32,
    scores: [i32; 3],
    note: Option<String>,
    meta: (bool, i64),
    tags: Vec<String>,
}

#[derive(Debug, PartialEq, RilsType, IntoRilsSlot, FromRilsSlot, FromRilsRef)]
struct Hero {
    name: String,
    pos: Point,
    inventory: Vec<Point>,
    status: Result<i32, String>,
    extra: Empty,
}

#[derive(Debug, PartialEq, RilsType, IntoRilsSlot, FromRilsSlot, FromRilsRef)]
struct Pair<A, B> {
    first: A,
    second: B,
}

// Explicit module-qualified name + `#[rils(crate = ::rils_bytecode)]` path form.
#[derive(
    Debug, PartialEq, DeriveRilsType, DeriveIntoRilsSlot, DeriveFromRilsSlot, DeriveFromRilsRef,
)]
#[rils(name = "geom::Vec2", crate = ::rils_bytecode)]
struct Vec2Path {
    x: f64,
    y: f64,
}

// String-literal crate path form.
#[derive(
    Debug, PartialEq, DeriveRilsType, DeriveIntoRilsSlot, DeriveFromRilsSlot, DeriveFromRilsRef,
)]
#[rils(name = "geom::Vec2", crate = "::rils_bytecode")]
struct Vec2StrCrate {
    y: f64,
    x: f64,
}

// Partial derive: contains `RilsValue`, so derives only RilsType + IntoRilsSlot + FromRilsSlot.
#[derive(RilsType, IntoRilsSlot, FromRilsSlot)]
#[rils(name = "Point")]
struct DynamicPoint {
    x: RilsValue,
    y: i32,
}

#[test]
fn typed_fn_roundtrips_derived_structs_generics_arrays_and_nested_records() {
    let compiled = compile(FIXTURE).unwrap();
    let bytes = compiled.to_bytes().unwrap();
    let deserialized = BytecodeModule::from_bytes(&bytes).unwrap();

    for module in [&compiled, &deserialized] {
        let linked = module.link(&BytecodeHost::standard()).unwrap();
        let mut vm = linked.instantiate().unwrap();

        let make_point = vm.typed_fn::<(i32, i32), Point>("make_point").unwrap();
        let shift_point = vm
            .typed_fn::<(Point, i32, i32), Point>("shift_point")
            .unwrap();
        let pt = make_point.call(&mut vm, (3, 7)).unwrap();
        assert_eq!(pt, Point { x: 3, y: 7 });
        assert_eq!(
            shift_point.call(&mut vm, (pt, 10, -2)).unwrap(),
            Point { x: 13, y: 5 }
        );

        let roundtrip_unit = vm
            .typed_fn::<(EmptyUnit,), EmptyUnit>("roundtrip_empty")
            .unwrap();
        assert_eq!(
            roundtrip_unit.call(&mut vm, (EmptyUnit,)).unwrap(),
            EmptyUnit
        );
        let roundtrip_braced = vm.typed_fn::<(Empty,), Empty>("roundtrip_empty").unwrap();
        assert_eq!(
            roundtrip_braced.call(&mut vm, (Empty {},)).unwrap(),
            Empty {}
        );

        let roundtrip_kw = vm
            .typed_fn::<(RecordWithKeywords,), RecordWithKeywords>("roundtrip_keywords")
            .unwrap();
        let kw_out = roundtrip_kw
            .call(
                &mut vm,
                (RecordWithKeywords {
                    r#type: "boss".to_owned(),
                    count: 4,
                    scores: [1, -5, 9],
                    note: Some("phase1".to_owned()),
                    meta: (true, 100),
                    tags: vec!["fire".to_owned()],
                },),
            )
            .unwrap();
        assert_eq!(
            kw_out,
            RecordWithKeywords {
                r#type: "boss".to_owned(),
                count: 5,
                scores: [2, -10, 18],
                note: Some("phase1".to_owned()),
                meta: (false, 110),
                tags: vec!["fire".to_owned(), "vm".to_owned()],
            }
        );

        let roundtrip_hero = vm.typed_fn::<(Hero,), Hero>("roundtrip_hero").unwrap();
        let hero_out = roundtrip_hero
            .call(
                &mut vm,
                (Hero {
                    name: "Phoebe".to_owned(),
                    pos: Point { x: 2, y: 4 },
                    inventory: vec![Point { x: 9, y: 8 }],
                    status: Ok(42),
                    extra: Empty {},
                },),
            )
            .unwrap();
        assert_eq!(
            hero_out,
            Hero {
                name: "Phoebe!".to_owned(),
                pos: Point { x: 3, y: 6 },
                inventory: vec![Point { x: 9, y: 8 }, Point { x: 2, y: 4 }],
                status: Ok(42),
                extra: Empty {},
            }
        );

        let hero_err = roundtrip_hero
            .call(
                &mut vm,
                (Hero {
                    name: "NPC".to_owned(),
                    pos: Point { x: 0, y: 0 },
                    inventory: Vec::new(),
                    status: Err("stunned".to_owned()),
                    extra: Empty {},
                },),
            )
            .unwrap();
        assert_eq!(hero_err.status, Err("stunned".to_owned()));

        let swap_pair = vm
            .typed_fn::<(Pair<i32, String>,), Pair<String, i32>>("swap_pair")
            .unwrap();
        assert_eq!(
            swap_pair
                .call(
                    &mut vm,
                    (Pair {
                        first: 7,
                        second: "seven".to_owned(),
                    },),
                )
                .unwrap(),
            Pair {
                first: "seven".to_owned(),
                second: 70,
            }
        );

        let scale_path = vm
            .typed_fn::<(Vec2Path, f64), Vec2Path>("scale_vec2")
            .unwrap();
        assert_eq!(
            scale_path
                .call(&mut vm, (Vec2Path { x: 1.5, y: -2.0 }, 4.0))
                .unwrap(),
            Vec2Path { x: 6.0, y: -8.0 }
        );

        let scale_str = vm
            .typed_fn::<(Vec2StrCrate, f64), Vec2StrCrate>("scale_vec2")
            .unwrap();
        assert_eq!(
            scale_str
                .call(&mut vm, (Vec2StrCrate { x: 2.0, y: 3.0 }, 0.5))
                .unwrap(),
            Vec2StrCrate { x: 1.0, y: 1.5 }
        );

        let sum_points = vm.typed_fn::<(Vec<Point>,), Point>("sum_points").unwrap();
        assert_eq!(
            sum_points
                .call(
                    &mut vm,
                    (vec![
                        Point { x: 1, y: 2 },
                        Point { x: 3, y: 4 },
                        Point { x: -1, y: 5 },
                    ],),
                )
                .unwrap(),
            Point { x: 3, y: 11 }
        );

        let roundtrip_arr = vm
            .typed_fn::<([Point; 2],), [Point; 2]>("roundtrip_array")
            .unwrap();
        assert_eq!(
            roundtrip_arr
                .call(&mut vm, ([Point { x: 1, y: 2 }, Point { x: 3, y: 4 }],))
                .unwrap(),
            [Point { x: 3, y: 4 }, Point { x: 1, y: 2 }]
        );

        // Mix derived struct with dynamic RilsValue field
        let make_dyn = vm
            .typed_fn::<(i32, i32), DynamicPoint>("make_point")
            .unwrap();
        let dyn_pt = make_dyn.call(&mut vm, (11, 22)).unwrap();
        assert_eq!(dyn_pt.x.get_cloned::<i32>().unwrap(), 11);
        assert_eq!(dyn_pt.y, 22);
    }
}

#[test]
fn typed_fn_rejects_mismatched_struct_name_and_generic_args() {
    let compiled = compile(FIXTURE).unwrap();
    let linked = compiled.link(&BytecodeHost::standard()).unwrap();

    #[derive(RilsType, IntoRilsSlot, FromRilsSlot)]
    #[rils(name = "other::Vec2")]
    struct WrongModuleVec2 {
        x: f64,
        y: f64,
    }

    assert!(
        linked
            .typed_fn::<(WrongModuleVec2, f64), WrongModuleVec2>("scale_vec2")
            .is_err()
    );
    assert!(
        linked
            .typed_fn::<(Pair<i64, String>,), Pair<String, i32>>("swap_pair")
            .is_err()
    );
}

#[test]
fn derived_struct_rils_type_metadata_matches_expected_canonical_types() {
    assert_eq!(
        Point::rils_type(),
        Type::Named {
            name: "Point".to_owned(),
            arguments: Vec::new(),
        }
    );
    assert_eq!(
        Vec2Path::rils_type(),
        Type::Named {
            name: "geom::Vec2".to_owned(),
            arguments: Vec::new(),
        }
    );
    assert_eq!(
        Pair::<i32, String>::rils_type(),
        Type::Named {
            name: "Pair".to_owned(),
            arguments: vec![Type::Integer(rils::IntegerType::I32), Type::String],
        }
    );
}

// ---------------------------------------------------------------------------
// Deterministic RawVmContext mock verifying safety & partial drop cleanup
// ---------------------------------------------------------------------------

struct MockRecordContext {
    sizes: HashMap<LayoutId, u32>,
    records: HashMap<LayoutId, Vec<(String, LayoutId, u32)>>,
}

impl MockRecordContext {
    fn new() -> Self {
        Self {
            sizes: HashMap::new(),
            records: HashMap::new(),
        }
    }

    fn add_scalar(&mut self, id: LayoutId, size: u32) {
        self.sizes.insert(id, size);
    }

    fn add_record(&mut self, id: LayoutId, size: u32, fields: Vec<(&str, LayoutId, u32)>) {
        self.sizes.insert(id, size);
        self.records.insert(
            id,
            fields
                .into_iter()
                .map(|(name, fl, off)| (name.to_owned(), fl, off))
                .collect(),
        );
    }
}

impl RawVmContext for MockRecordContext {
    fn layout_view(&self, id: LayoutId) -> RawLayoutView {
        let size = self.sizes.get(&id).copied().unwrap_or(0);
        RawLayoutView {
            size,
            align: 4,
            is_copy: true,
            needs_drop: true,
            contains_refs: false,
        }
    }

    unsafe fn deref_vm_ref(&self, _ref_ptr: *const u8) -> Option<*mut u8> {
        None
    }

    unsafe fn check_ref_escape(
        &self,
        _value_ptr: *const u8,
        _value_layout: LayoutId,
        _target_ref_ptr: *const u8,
    ) -> Result<(), RawNativeError> {
        Ok(())
    }

    unsafe fn call_fn_reentrant(
        &mut self,
        _fn_id: u32,
        _args: &[RawSlot],
        _ret: *mut u8,
        _ret_layout: LayoutId,
    ) -> Result<(), RawNativeError> {
        unreachable!()
    }

    unsafe fn call_callable_reentrant(
        &mut self,
        _callable_ptr: *const u8,
        _args: &[RawSlot],
        _ret: *mut u8,
        _ret_layout: LayoutId,
    ) -> Result<(), RawNativeError> {
        unreachable!()
    }

    fn write_output(&self, _text: &str, _newline: bool) -> Result<(), RawNativeError> {
        Ok(())
    }

    unsafe fn format_value(
        &mut self,
        _value_ptr: *const u8,
        _layout: LayoutId,
        _spec: &rils_native::FormatSpec,
    ) -> Result<String, RawNativeError> {
        unreachable!()
    }

    fn record_field_count(&self, id: LayoutId) -> Option<usize> {
        self.records.get(&id).map(Vec::len)
    }

    fn record_field_layout(&self, id: LayoutId, name: &str) -> Option<(LayoutId, u32)> {
        self.records.get(&id)?.iter().find_map(
            |(n, fl, off)| {
                if n == name { Some((*fl, *off)) } else { None }
            },
        )
    }

    unsafe fn drop_slot_in_place(&self, ptr: *mut u8, id: LayoutId) {
        // Record drops via interior mutability in tests? Use raw cast only in single-threaded test
        // helper below — instead, track in a Cell/RefCell.
        let _ = (ptr, id);
    }
}

struct TrackingMockContext {
    inner: MockRecordContext,
    base_addr: usize,
    drops: std::cell::RefCell<Vec<(usize, LayoutId)>>,
}

impl TrackingMockContext {
    fn new(base_addr: usize) -> Self {
        Self {
            inner: MockRecordContext::new(),
            base_addr,
            drops: std::cell::RefCell::new(Vec::new()),
        }
    }

    fn take_drops(&self) -> Vec<(usize, LayoutId)> {
        std::mem::take(&mut *self.drops.borrow_mut())
    }
}

impl RawVmContext for TrackingMockContext {
    fn layout_view(&self, id: LayoutId) -> RawLayoutView {
        self.inner.layout_view(id)
    }

    unsafe fn deref_vm_ref(&self, ref_ptr: *const u8) -> Option<*mut u8> {
        unsafe { self.inner.deref_vm_ref(ref_ptr) }
    }

    unsafe fn check_ref_escape(
        &self,
        value_ptr: *const u8,
        value_layout: LayoutId,
        target_ref_ptr: *const u8,
    ) -> Result<(), RawNativeError> {
        unsafe {
            self.inner
                .check_ref_escape(value_ptr, value_layout, target_ref_ptr)
        }
    }

    unsafe fn call_fn_reentrant(
        &mut self,
        fn_id: u32,
        args: &[RawSlot],
        ret: *mut u8,
        ret_layout: LayoutId,
    ) -> Result<(), RawNativeError> {
        unsafe { self.inner.call_fn_reentrant(fn_id, args, ret, ret_layout) }
    }

    unsafe fn call_callable_reentrant(
        &mut self,
        callable_ptr: *const u8,
        args: &[RawSlot],
        ret: *mut u8,
        ret_layout: LayoutId,
    ) -> Result<(), RawNativeError> {
        unsafe {
            self.inner
                .call_callable_reentrant(callable_ptr, args, ret, ret_layout)
        }
    }

    fn write_output(&self, text: &str, newline: bool) -> Result<(), RawNativeError> {
        self.inner.write_output(text, newline)
    }

    unsafe fn format_value(
        &mut self,
        value_ptr: *const u8,
        layout: LayoutId,
        spec: &rils_native::FormatSpec,
    ) -> Result<String, RawNativeError> {
        unsafe { self.inner.format_value(value_ptr, layout, spec) }
    }

    fn record_field_count(&self, id: LayoutId) -> Option<usize> {
        self.inner.record_field_count(id)
    }

    fn record_field_layout(&self, id: LayoutId, name: &str) -> Option<(LayoutId, u32)> {
        self.inner.record_field_layout(id, name)
    }

    unsafe fn drop_slot_in_place(&self, ptr: *mut u8, id: LayoutId) {
        self.drops
            .borrow_mut()
            .push(((ptr as usize).saturating_sub(self.base_addr), id));
    }
}

#[derive(Debug, PartialEq, RilsType, IntoRilsSlot, FromRilsSlot, FromRilsRef)]
struct Quad {
    a: i32,
    b: i32,
    c: i32,
    d: i32,
}

#[test]
fn layout_mismatch_and_partial_failures_drop_exactly_the_right_slots() {
    let mut buf = [0u8; 32];
    let base = buf.as_mut_ptr() as usize;
    let mut ctx = TrackingMockContext::new(base);

    let i32_id = LayoutId(1);
    let bad_i32_id = LayoutId(2); // wrong size -> triggers field read/write Err!
    ctx.inner.add_scalar(i32_id, 4);
    ctx.inner.add_scalar(bad_i32_id, 8);

    // 1. Partial write failure on field `c` (index 2): fields `b` (off 4) then `a` (off 0) must be dropped in reverse!
    let rec_bad_c = LayoutId(10);
    ctx.inner.add_record(
        rec_bad_c,
        24,
        vec![
            ("a", i32_id, 0),
            ("b", i32_id, 4),
            ("c", bad_i32_id, 8),
            ("d", i32_id, 16),
        ],
    );
    let err = unsafe {
        Quad {
            a: 1,
            b: 2,
            c: 3,
            d: 4,
        }
        .write_to_slot(buf.as_mut_ptr(), rec_bad_c, &mut ctx)
    }
    .unwrap_err();
    assert!(err.contains("layout size mismatch"), "{err}");
    assert_eq!(ctx.take_drops(), vec![(4, i32_id), (0, i32_id)]);

    // 2. Partial read failure on field `b` (index 1): remaining unread fields `c` (off 8) and `d` (off 16) must be dropped!
    let rec_bad_b = LayoutId(11);
    ctx.inner.add_record(
        rec_bad_b,
        24,
        vec![
            ("a", i32_id, 0),
            ("b", bad_i32_id, 4),
            ("c", i32_id, 12),
            ("d", i32_id, 16),
        ],
    );
    let err = unsafe { Quad::read_from_slot(buf.as_mut_ptr(), rec_bad_b, &mut ctx) }.unwrap_err();
    assert!(err.contains("layout size mismatch"), "{err}");
    assert_eq!(ctx.take_drops(), vec![(12, i32_id), (16, i32_id)]);

    // 3. Field count mismatch: write drops nothing, read drops whole slot (offset 0, rec_wrong_count).
    let rec_wrong_count = LayoutId(12);
    ctx.inner
        .add_record(rec_wrong_count, 8, vec![("a", i32_id, 0), ("b", i32_id, 4)]);
    let err_w = unsafe {
        Quad {
            a: 1,
            b: 2,
            c: 3,
            d: 4,
        }
        .write_to_slot(buf.as_mut_ptr(), rec_wrong_count, &mut ctx)
    }
    .unwrap_err();
    assert!(err_w.contains("expected 4 fields, found 2"), "{err_w}");
    assert_eq!(ctx.take_drops(), Vec::new());

    let err_r =
        unsafe { Quad::read_from_slot(buf.as_mut_ptr(), rec_wrong_count, &mut ctx) }.unwrap_err();
    assert!(err_r.contains("expected 4 fields, found 2"), "{err_r}");
    assert_eq!(ctx.take_drops(), vec![(0, rec_wrong_count)]);

    // 4. Missing field name: write drops nothing, read drops whole slot.
    let rec_missing_field = LayoutId(13);
    ctx.inner.add_record(
        rec_missing_field,
        16,
        vec![
            ("a", i32_id, 0),
            ("b", i32_id, 4),
            ("c", i32_id, 8),
            ("z", i32_id, 12),
        ],
    );
    let err_w = unsafe {
        Quad {
            a: 1,
            b: 2,
            c: 3,
            d: 4,
        }
        .write_to_slot(buf.as_mut_ptr(), rec_missing_field, &mut ctx)
    }
    .unwrap_err();
    assert!(err_w.contains("missing field `d`"), "{err_w}");
    assert_eq!(ctx.take_drops(), Vec::new());

    let err_r =
        unsafe { Quad::read_from_slot(buf.as_mut_ptr(), rec_missing_field, &mut ctx) }.unwrap_err();
    assert!(err_r.contains("missing field `d`"), "{err_r}");
    assert_eq!(ctx.take_drops(), vec![(0, rec_missing_field)]);

    // 5. FromRilsRef happy path reads fields by name without dropping anything!
    let rec_ok = LayoutId(14);
    ctx.inner.add_record(
        rec_ok,
        16,
        vec![
            ("d", i32_id, 0),
            ("c", i32_id, 4),
            ("b", i32_id, 8),
            ("a", i32_id, 12),
        ],
    );
    unsafe {
        ptr::write(buf.as_mut_ptr().add(0).cast::<i32>(), 40);
        ptr::write(buf.as_mut_ptr().add(4).cast::<i32>(), 30);
        ptr::write(buf.as_mut_ptr().add(8).cast::<i32>(), 20);
        ptr::write(buf.as_mut_ptr().add(12).cast::<i32>(), 10);
    }
    let borrowed = unsafe { Quad::read_from_ref(buf.as_ptr(), rec_ok, &mut ctx) }.unwrap();
    assert_eq!(
        borrowed,
        Quad {
            a: 10,
            b: 20,
            c: 30,
            d: 40,
        }
    );
    assert_eq!(ctx.take_drops(), Vec::new());
}
