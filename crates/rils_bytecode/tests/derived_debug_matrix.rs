use std::{cell::RefCell, rc::Rc};

use rils_bytecode::{BytecodeHost, BytecodeModule, compile};

#[test]
fn derived_debug_propagates_the_script_callback_error_with_its_span() {
    let source = include_str!("fixtures/format_callback_failure.rils");
    let module = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    let error = rils_runtime::Engine::new().eval_value(source).unwrap_err();
    assert!(
        error.to_string().contains("context callback failure"),
        "{error}"
    );
    assert_eq!(error.span().start, source.find("assert!").unwrap());
    let mut host = BytecodeHost::standard();
    host.set_output_handler(|_, _| Ok(())).unwrap();
    for module in [module, loaded] {
        let error = module.execute_value_with_host(&host).unwrap_err();
        assert!(
            error.message.contains("context callback failure"),
            "{error}"
        );
        assert!(
            error.span.start == source.find("assert!").unwrap()
                && source[error.span.start..error.span.end].contains("assert"),
            "{error:?}"
        );
    }
}

#[test]
fn derived_debug_preserves_custom_children_and_all_variant_shapes() {
    let source = include_str!("fixtures/derived_debug_matrix.rils");
    let module = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    let output = Rc::new(RefCell::new(String::new()));
    let capture = output.clone();
    let handler = move |text: &str, newline: bool| {
        capture.borrow_mut().push_str(text);
        if newline {
            capture.borrow_mut().push('\n');
        }
        Ok(())
    };
    let mut engine = rils_runtime::Engine::new();
    engine.set_output_handler(handler.clone());
    let mut host = BytecodeHost::standard();
    host.set_output_handler(handler).unwrap();
    let expected = concat!(
        "Outer { choice: Choice::One(custom), empty: Empty {} }\n",
        "Outer {\n    choice: Choice::One(\n        custom,\n    ),\n    empty: Empty {},\n}\n",
        "Choice::Unit|Choice::Record { leaf: custom }|Choice::EmptyTuple()\n",
        "Choice::Unit|Choice::Record {\n    leaf: custom,\n}|Choice::EmptyTuple()\n",
    );
    let result = engine.eval_value(source).unwrap();
    assert_eq!(result.get_cloned::<i32>(), Ok(42));
    assert_eq!(*output.borrow(), expected, "interpreter");
    for (backend, module) in [("VM", module), ("loaded VM", loaded)] {
        output.borrow_mut().clear();
        let result = module.execute_value_with_host(&host).unwrap();
        assert_eq!(result.get_cloned::<i32>(), Ok(42), "{backend}");
        assert_eq!(*output.borrow(), expected, "{backend}");
    }
}
