use std::{cell::RefCell, rc::Rc};

use rils_bytecode::{BytecodeHost, BytecodeModule, compile};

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
