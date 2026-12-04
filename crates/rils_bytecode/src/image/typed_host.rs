//! Strongly-typed zero-`Value` Rust host embedding API (`RilsType`, `IntoRilsSlot`,
//! `FromRilsSlot`, `TypedFn`, and `BytecodeHost::register_typed*`).

use crate::types::Type;

mod fn_handle;
mod host_args;
mod slots;

pub use fn_handle::{MAX_TYPED_ARGS, RilsArgs, TypedFn};
pub use host_args::{RawHostFn, RilsHostArgs, TypedFallibleHostHandler, TypedHostHandler};
pub use slots::{FromRilsRef, FromRilsSlot, IntoRilsSlot, RefArg, RefStr, RilsType};

/// Checks whether a Rust-side expected [`Type`] (where [`Type::Unknown`] acts as a wildcard for
/// dynamic [`rils_execution::RilsValue`]) matches a concrete Rils bytecode [`Type`].
pub(in crate::image) fn typed_type_matches(expected: &Type, actual: &Type) -> bool {
    if matches!(expected, Type::Unknown) {
        return true;
    }
    match (expected, actual) {
        (Type::Option(e), Type::Option(a)) => typed_type_matches(e, a),
        (Type::Result(eo, ee), Type::Result(ao, ae)) => {
            typed_type_matches(eo, ao) && typed_type_matches(ee, ae)
        }
        (Type::Tuple(es), Type::Tuple(as_)) => {
            es.len() == as_.len()
                && es
                    .iter()
                    .zip(as_.iter())
                    .all(|(e, a)| typed_type_matches(e, a))
        }
        (
            Type::Array {
                element: ee,
                length: el,
            },
            Type::Array {
                element: ae,
                length: al,
            },
        ) => el == al && typed_type_matches(ee, ae),
        (
            Type::Reference {
                mutable: em,
                inner: ei,
            },
            Type::Reference {
                mutable: am,
                inner: ai,
            },
        ) => em == am && typed_type_matches(ei, ai),
        (
            Type::Named {
                name: en,
                arguments: ea,
            },
            Type::Named {
                name: an,
                arguments: aa,
            },
        ) => {
            (en == an || an.rsplit("::").next() == Some(en.as_str()))
                && ea.len() == aa.len()
                && ea
                    .iter()
                    .zip(aa.iter())
                    .all(|(e, a)| typed_type_matches(e, a))
        }
        _ => expected == actual,
    }
}

#[cfg(test)]
mod tests {
    use std::ptr::{self, NonNull};

    use rils_native::RawSlot;

    use super::*;
    use crate::{
        BytecodeHost, ExecutionLimits, compile,
        image::{
            Span, VmString,
            borrow::{BorrowHeader, VmRef},
            raw_native::VmRawContext,
            vm::{VirtualMachine, VmState},
        },
        types::IntegerType,
    };

    #[test]
    fn ref_arg_reads_linear_stack_references_without_consuming_target() {
        let source = r#"
            pub fn probe(a: &i32, b: &string) -> usize {
                let _ = *a;
                b.len()
            }
        "#;
        let module = compile(source).unwrap();
        let linked = module.link(&BytecodeHost::standard()).unwrap();
        let ref_i32_id = linked
            .layout_table()
            .layout_id(&Type::Reference {
                mutable: false,
                inner: Box::new(Type::Integer(IntegerType::I32)),
            })
            .unwrap();
        let ref_str_id = linked
            .layout_table()
            .layout_id(&Type::Reference {
                mutable: false,
                inner: Box::new(Type::String),
            })
            .unwrap();
        let usize_id = linked
            .layout_table()
            .layout_id(&Type::Integer(IntegerType::Usize))
            .unwrap();

        let mut state = VmState::new(None, ExecutionLimits::default());
        let mut vm = VirtualMachine::from_linked(&linked.inner, &mut state);
        let mut ctx = VmRawContext {
            vm: &mut vm,
            span: Span::default(),
        };

        let mut num = 21i32;
        let mut text = VmString::from_str("rils");
        let hdr_n = BorrowHeader::with_coarse(0, 0, true);
        let hdr_s = BorrowHeader::with_coarse(0, 0, true);
        let mut ref_n = unsafe {
            VmRef::new_stack(
                NonNull::new_unchecked((&mut num as *mut i32).cast::<u8>()),
                &hdr_n,
                false,
            )
        }
        .unwrap();
        let mut ref_s = unsafe {
            VmRef::new_stack(
                NonNull::new_unchecked((&mut text as *mut VmString).cast::<u8>()),
                &hdr_s,
                false,
            )
        }
        .unwrap();

        let handler = |a: RefArg<i32>, s: RefArg<String>| (a.0 as usize) + s.0.len();
        let mut out = 0usize;
        let args = [
            RawSlot {
                ptr: (&mut ref_n as *mut VmRef).cast::<u8>(),
                layout_id: ref_i32_id,
                is_ref: true,
            },
            RawSlot {
                ptr: (&mut ref_s as *mut VmRef).cast::<u8>(),
                layout_id: ref_str_id,
                is_ref: true,
            },
        ];
        let ret = RawSlot {
            ptr: (&mut out as *mut usize).cast::<u8>(),
            layout_id: usize_id,
            is_ref: false,
        };
        unsafe { handler.invoke_raw(&mut ctx, &args, ret) }.unwrap();
        assert_eq!(out, 25);
        // Verify original targets remain intact and valid
        assert_eq!(num, 21);
        assert_eq!(text.as_str(), "rils");
        unsafe {
            ptr::read(&ref_n).drop_ref();
            ptr::read(&ref_s).drop_ref();
        }
    }

    #[test]
    fn from_rils_ref_reads_composites_without_consuming_targets() {
        let source = r#"
            pub fn probe(
                opt: &Option<string>,
                res: &Result<i32, string>,
                tup: &(i32, string),
                arr: &[i32; 3],
                vec: &Vec<string>
            ) -> usize {
                opt;
                res;
                tup;
                arr;
                vec.len()
            }
        "#;
        let module = compile(source).unwrap();
        let linked = module.link(&BytecodeHost::standard()).unwrap();
        let opt_id = linked
            .layout_table()
            .layout_id(&Option::<String>::rils_type())
            .unwrap();
        let res_id = linked
            .layout_table()
            .layout_id(&Result::<i32, String>::rils_type())
            .unwrap();
        let tup_id = linked
            .layout_table()
            .layout_id(&<(i32, String)>::rils_type())
            .unwrap();
        let arr_id = linked
            .layout_table()
            .layout_id(&<[i32; 3]>::rils_type())
            .unwrap();
        let vec_id = linked
            .layout_table()
            .layout_id(&Vec::<String>::rils_type())
            .unwrap();

        let mut state = VmState::new(None, ExecutionLimits::default());
        let mut vm = VirtualMachine::from_linked(&linked.inner, &mut state);
        let mut ctx = VmRawContext {
            vm: &mut vm,
            span: Span::default(),
        };

        let mut opt_buf = [0u128; 4];
        let mut res_buf = [0u128; 4];
        let mut tup_buf = [0u128; 4];
        let mut arr_buf = [0u128; 4];
        let mut vec_buf = [0u128; 4];

        unsafe {
            Some("hello".to_owned())
                .write_to_slot(opt_buf.as_mut_ptr().cast::<u8>(), opt_id, &mut ctx)
                .unwrap();
            Result::<i32, String>::Err("oops".to_owned())
                .write_to_slot(res_buf.as_mut_ptr().cast::<u8>(), res_id, &mut ctx)
                .unwrap();
            (7i32, "pair".to_owned())
                .write_to_slot(tup_buf.as_mut_ptr().cast::<u8>(), tup_id, &mut ctx)
                .unwrap();
            [10i32, 20, 30]
                .write_to_slot(arr_buf.as_mut_ptr().cast::<u8>(), arr_id, &mut ctx)
                .unwrap();
            vec!["a".to_owned(), "bc".to_owned()]
                .write_to_slot(vec_buf.as_mut_ptr().cast::<u8>(), vec_id, &mut ctx)
                .unwrap();

            // Read twice via FromRilsRef to prove the original slots are never moved/consumed.
            for _ in 0..2 {
                assert_eq!(
                    Option::<String>::read_from_ref(
                        opt_buf.as_ptr().cast::<u8>(),
                        opt_id,
                        &mut ctx
                    )
                    .unwrap(),
                    Some("hello".to_owned())
                );
                assert_eq!(
                    Result::<i32, String>::read_from_ref(
                        res_buf.as_ptr().cast::<u8>(),
                        res_id,
                        &mut ctx
                    )
                    .unwrap(),
                    Err("oops".to_owned())
                );
                assert_eq!(
                    <(i32, String)>::read_from_ref(tup_buf.as_ptr().cast::<u8>(), tup_id, &mut ctx)
                        .unwrap(),
                    (7, "pair".to_owned())
                );
                assert_eq!(
                    <[i32; 3]>::read_from_ref(arr_buf.as_ptr().cast::<u8>(), arr_id, &mut ctx)
                        .unwrap(),
                    [10, 20, 30]
                );
                assert_eq!(
                    Vec::<String>::read_from_ref(vec_buf.as_ptr().cast::<u8>(), vec_id, &mut ctx)
                        .unwrap(),
                    vec!["a".to_owned(), "bc".to_owned()]
                );
            }

            // Finally consume and drop cleanly via FromRilsSlot.
            assert_eq!(
                Option::<String>::read_from_slot(
                    opt_buf.as_mut_ptr().cast::<u8>(),
                    opt_id,
                    &mut ctx
                )
                .unwrap(),
                Some("hello".to_owned())
            );
            assert_eq!(
                Result::<i32, String>::read_from_slot(
                    res_buf.as_mut_ptr().cast::<u8>(),
                    res_id,
                    &mut ctx
                )
                .unwrap(),
                Err("oops".to_owned())
            );
            assert_eq!(
                <(i32, String)>::read_from_slot(
                    tup_buf.as_mut_ptr().cast::<u8>(),
                    tup_id,
                    &mut ctx
                )
                .unwrap(),
                (7, "pair".to_owned())
            );
            assert_eq!(
                <[i32; 3]>::read_from_slot(arr_buf.as_mut_ptr().cast::<u8>(), arr_id, &mut ctx)
                    .unwrap(),
                [10, 20, 30]
            );
            assert_eq!(
                Vec::<String>::read_from_slot(vec_buf.as_mut_ptr().cast::<u8>(), vec_id, &mut ctx)
                    .unwrap(),
                vec!["a".to_owned(), "bc".to_owned()]
            );
        }
    }
}
