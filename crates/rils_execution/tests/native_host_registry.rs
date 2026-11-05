use std::collections::BTreeSet;

#[test]
fn every_declared_host_function_is_registered_with_its_declared_signature() {
    let functions = rils_execution::standard_library::bytecode_host_functions();
    let expected = rils_builtins::BUILTINS
        .iter()
        .filter(|declaration| {
            declaration.kind == rils_builtins::BuiltinKind::Function
                && matches!(declaration.backend, rils_builtins::BuiltinBackend::Host(_))
        })
        .collect::<Vec<_>>();
    assert_eq!(functions.len(), expected.len());
    assert_eq!(
        functions
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<BTreeSet<_>>()
            .len(),
        expected.len()
    );
    for declaration in expected {
        let (_, function) = functions
            .iter()
            .find(|(name, _)| name == declaration.path)
            .unwrap();
        assert_eq!(
            function.signature,
            rils_frontend::standard_library::standard_function_signature(declaration.path)
        );
        // Host functions must keep the capability-checked import path.
        assert!(rils_builtins::native_function(declaration.path).is_none());
        if let Some(parameters) = &function.signature.as_ref().unwrap().parameters {
            let wrong_arity =
                vec![rils_execution::value::native_unit().into(); parameters.len() + 1];
            let error = (function.function)(&wrong_arity).unwrap_err();
            assert!(error.contains("expects"), "{}: {error}", declaration.path);
        }
    }
}
