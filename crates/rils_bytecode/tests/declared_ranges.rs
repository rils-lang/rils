use rils_bytecode::{BytecodeModule, compile};

fn succeeds(source: &str) {
    let output = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let capture = output.clone();
    let handler = move |text: &str, _: bool| {
        capture.borrow_mut().push(text.to_owned());
        Ok(())
    };
    let mut engine = rils_runtime::Engine::new();
    engine.set_output_handler(handler.clone());
    let interpreted = engine
        .eval_value(source)
        .unwrap_or_else(|e| panic!("{source}\n{e}"));
    let mut host = rils_bytecode::BytecodeHost::standard();
    host.set_output_handler(handler).unwrap();
    let module = compile(source).unwrap_or_else(|e| panic!("{source}\n{e}"));
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    for value in [
        interpreted,
        module.execute_value_with_host(&host).unwrap(),
        loaded.execute_value_with_host(&host).unwrap(),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true), "{source}");
    }
    if source.contains("println!") {
        assert_eq!(*output.borrow(), vec!["2..4 2..4"; 3]);
    }
}

#[test]
fn declared_integer_instances_share_construction_iteration_and_traits() {
    for ty in [
        "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize",
    ] {
        succeeds(&include_str!("fixtures/declared_ranges/matrix.rils").replace("__TYPE__", ty));
    }
}

#[test]
fn projected_ranges_keep_aliases_and_independent_clones() {
    succeeds(include_str!("fixtures/declared_ranges/projection.rils"));
}

#[test]
fn unsupported_instances_and_mixed_bounds_are_rejected_before_execution() {
    for expression in [
        "0.0f32..2.0f32",
        "false..true",
        "1i8..3u8",
        "Range::from_bounds(1.0f64, 3.0f64)",
    ] {
        let source = include_str!("fixtures/declared_ranges/invalid.rils")
            .replace("__EXPRESSION__", expression);
        assert!(
            compile(&source).is_err(),
            "compiled unsupported instance: {source}"
        );
        assert!(
            rils_runtime::eval_value(&source).is_err(),
            "executed unsupported instance: {source}"
        );
    }
}
