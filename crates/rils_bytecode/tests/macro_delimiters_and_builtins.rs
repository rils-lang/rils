use rils_bytecode::{BytecodeHost, BytecodeModule, compile};
use std::{cell::RefCell, rc::Rc};

#[test]
fn macro_delimiters_and_builtins_agree_across_interpreter_and_vm() {
    let source = include_str!("fixtures/macro_delimiters_and_builtins.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for value in [
        interpreted,
        compiled.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true));
    }
}

#[test]
fn brace_delimited_println_works_without_semicolons_across_backends() {
    let source = include_str!("fixtures/macro_delimiters_and_builtins/brace_println.rils");
    let output = Rc::new(RefCell::new(Vec::new()));

    let mut engine = rils_runtime::Engine::new();
    let captured = output.clone();
    engine.set_output_handler(move |text, newline| {
        captured.borrow_mut().push((text.to_owned(), newline));
        Ok(())
    });
    assert_eq!(
        engine.eval_value(source).unwrap().get_cloned::<bool>(),
        Ok(true)
    );
    let expected = vec![("line-one".to_owned(), true), ("line-2".to_owned(), true)];
    assert_eq!(output.take(), expected);

    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    let mut host = BytecodeHost::standard();
    let captured = output.clone();
    host.set_output_handler(move |text, newline| {
        captured.borrow_mut().push((text.to_owned(), newline));
        Ok(())
    })
    .unwrap();
    for module in [&compiled, &loaded] {
        assert_eq!(
            module
                .execute_value_with_host(&host)
                .unwrap()
                .get_cloned::<bool>(),
            Ok(true)
        );
        assert_eq!(output.take(), expected);
    }
}

#[test]
fn assert_eq_and_assert_ne_failures_keep_messages_and_spans_across_backends() {
    let cases: &[(&str, &str, &[&str])] = &[
        (
            "assert_eq_default",
            include_str!("fixtures/macro_delimiters_and_builtins/assert_eq_default.rils"),
            &["assertion `left == right` failed", "left: 1", "right: 2"],
        ),
        (
            "assert_eq_custom",
            include_str!("fixtures/macro_delimiters_and_builtins/assert_eq_custom.rils"),
            &[
                "assertion `left == right` failed: idx=3",
                "left: \"a\"",
                "right: \"b\"",
            ],
        ),
        (
            "assert_ne_default",
            include_str!("fixtures/macro_delimiters_and_builtins/assert_ne_default.rils"),
            &[
                "assertion `left != right` failed",
                "left: [1, 2]",
                "right: [1, 2]",
            ],
        ),
        (
            "assert_ne_custom",
            include_str!("fixtures/macro_delimiters_and_builtins/assert_ne_custom.rils"),
            &[
                "assertion `left != right` failed: dup 7",
                "left: 7",
                "right: 7",
            ],
        ),
        (
            "assert_eq_side_effect_once_on_fail",
            include_str!(
                "fixtures/macro_delimiters_and_builtins/assert_eq_side_effect_once_on_fail.rils"
            ),
            &[
                "assertion `left == right` failed: calls=1",
                "left: 1",
                "right: 99",
            ],
        ),
    ];

    for &(label, source, needles) in cases {
        let interp_err = rils_runtime::eval_value(source)
            .expect_err(&format!("interpreter should fail for {label}"))
            .to_string();
        for needle in needles {
            assert!(
                interp_err.contains(needle),
                "interpreter {label}: expected `{needle}` in `{interp_err}`"
            );
        }

        let compiled = compile(source).unwrap();
        let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
        for module in [&compiled, &loaded] {
            let vm_err = module
                .execute_value()
                .expect_err(&format!("VM should fail for {label}"));
            assert!(
                vm_err.span.end > vm_err.span.start,
                "VM {label} lost source span: {vm_err}"
            );
            for needle in needles {
                assert!(
                    vm_err.message.contains(needle),
                    "VM {label}: expected `{needle}` in `{}`",
                    vm_err.message
                );
            }
        }
    }
}
