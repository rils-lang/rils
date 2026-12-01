use rils_bytecode::{BytecodeModule, compile};

#[test]
fn conditional_candidates_preserve_cross_file_trait_aliases() {
    let entry = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/generic_bindings/member_project/main.rils");
    let interpreted = rils_runtime::Engine::new().eval_file_value(&entry).unwrap();
    let module = rils_bytecode::compile_file(&entry).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    for value in [
        interpreted,
        module.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true));
    }
}

#[test]
fn conditional_candidates_choose_signature_and_body_in_every_backend() {
    for source in [
        include_str!("fixtures/generic_bindings/conditional_members.rils"),
        include_str!("fixtures/generic_bindings/conditional_enum_members.rils"),
        include_str!("fixtures/generic_bindings/conditional_bound_members.rils"),
        include_str!("fixtures/generic_bindings/conditional_parameterized_members.rils"),
        include_str!("fixtures/generic_bindings/conditional_field_members.rils"),
        include_str!("fixtures/generic_bindings/member_inherent.rils"),
        include_str!("fixtures/generic_bindings/member_qualified.rils"),
        include_str!("fixtures/generic_bindings/inherent_bounds.rils"),
    ] {
        let interpreted = rils_runtime::eval_value(source).unwrap();
        let module = compile(source).unwrap();
        let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
        for value in [
            interpreted,
            module.execute_value().unwrap(),
            loaded.execute_value().unwrap(),
        ] {
            assert_eq!(value.get_cloned::<bool>(), Ok(true));
        }
    }
}

#[test]
fn unused_bodies_must_prove_inherent_impl_bounds() {
    let template = include_str!("fixtures/generic_bindings/inherent_bound_missing.rils");
    for body in [
        "item.copy_only();",
        "let method = item.copy_only;",
        "Wrap::<U>::new(value);",
        "Wrap::<U>::copy_only(&item);",
        "Wrap::new(value);",
        "let empty: Option<Wrap<U>> = Wrap::empty();",
        "let factory: fn(U) -> Wrap<U> = Wrap::new;",
    ] {
        let source = template.replace("item.copy_only();", body);
        for error in [
            rils_runtime::eval_value(&source)
                .expect_err(body)
                .to_string(),
            compile(&source).err().expect(body).to_string(),
        ] {
            assert!(
                error.contains("`U` does not implement required trait `Copy`"),
                "{body}: {error}"
            );
        }
    }
}

#[test]
fn inherent_bounds_use_the_entire_receiver_in_its_own_scope() {
    let template = include_str!("fixtures/generic_bindings/inherent_bound_missing.rils");
    for (parameters, receiver, missing) in [
        ("U, V: Copy", "U", "U"),
        ("U: Clone", "U", "U"),
        ("U", "(U, bool)", "(U, bool)"),
        ("U", "string", "string"),
    ] {
        let source = template.replace(
            "unused<U>(item: Wrap<U>",
            &format!("unused<{parameters}>(item: Wrap<{receiver}>"),
        );
        let expected = format!("`{missing}` does not implement required trait `Copy`");
        for error in [
            rils_runtime::eval_value(&source)
                .expect_err(&source)
                .to_string(),
            compile(&source).err().expect(&source).to_string(),
        ] {
            assert!(error.contains(&expected), "{error}");
        }
    }
    let conflict = template
        .replace(
            "fn unused<U>(item: Wrap<U>, value: U)",
            "fn unused<A, B: Copy>(left: A, right: B)",
        )
        .replace("item.copy_only();", "Wrap::pair(left, right);");
    for error in [
        rils_runtime::eval_value(&conflict)
            .expect_err(&conflict)
            .to_string(),
        compile(&conflict).err().expect(&conflict).to_string(),
    ] {
        assert!(
            error.contains("cannot infer consistent owner type arguments for method `pair`"),
            "{error}"
        );
    }
}

#[test]
fn unavailable_and_ambiguous_candidates_are_rejected() {
    for (source, message) in [
        (
            include_str!("fixtures/generic_bindings/member_ambiguous.rils"),
            "ambiguous",
        ),
        (
            include_str!("fixtures/generic_bindings/member_unavailable.rils"),
            "does not implement required trait",
        ),
        (
            include_str!("fixtures/generic_bindings/projection_ambiguous.rils"),
            "ambiguous",
        ),
        (
            include_str!("fixtures/generic_bindings/projection_unavailable.rils"),
            "associated type",
        ),
    ] {
        let error = rils_runtime::eval_value(source).unwrap_err().to_string();
        assert!(error.contains(message), "{error}");
        let error = compile(source).err().expect(source).to_string();
        assert!(error.contains(message), "{error}");
    }
}
