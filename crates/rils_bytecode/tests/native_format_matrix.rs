use std::{cell::RefCell, rc::Rc};

use rils_bytecode::{BytecodeHost, BytecodeModule, compile};

#[test]
fn borrowed_scalars_and_custom_formatters_agree_across_backends() {
    let source = include_str!("fixtures/native_format_matrix.rils");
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
    let expected = concat!(
        "+0000042|0x0000002a|0b101010|0o52|2A\n",
        "+0000042|0x0000002a|0b101010|0o52|2A\n",
        "+0001.25|1.25e0|1.25E0\n",
        "+0001.25|1.25e0|1.25E0\n",
        "*é水🦋**|\"é水🦋\\n\\\"\\\\\"|'\\n'\n",
        "*é水🦋**|\"é水🦋\\n\\\"\\\\\"|'\\n'\n",
        "custom display|custom debug|  custom display\n",
        "Wrapper { label: custom debug }\n",
    );
    let mut engine = rils_runtime::Engine::new();
    engine.set_output_handler(handler.clone());
    let value = engine.eval_value(source).unwrap();
    assert_eq!(value.get_cloned::<i32>().unwrap(), 42);
    assert_eq!(*output.borrow(), expected, "interpreter");

    let mut host = BytecodeHost::standard();
    host.set_output_handler(handler).unwrap();
    for (backend, module) in [("VM", module), ("loaded VM", loaded)] {
        output.borrow_mut().clear();
        let value = module.execute_value_with_host(&host).unwrap();
        assert_eq!(value.get_cloned::<i32>().unwrap(), 42, "{backend}");
        assert_eq!(*output.borrow(), expected, "{backend}");
    }
}
