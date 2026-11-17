use rils_frontend::{analysis::analyze_program, lex, parse};

#[test]
fn trait_impl_targets_publish_resolved_source_members() {
    use rils_frontend::{Type, analysis::analyze};
    let source = include_str!("fixtures/trait_impl_targets/completion.rils");
    let analysis = analyze(source).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    for target in [
        Type::Bool,
        Type::Named {
            name: "Vec".into(),
            arguments: vec![Type::I32],
        },
    ] {
        assert!(
            analysis
                .declared_trait_members(&target)
                .iter()
                .any(|(owner, name, signature)| owner == &Type::named("Inspect")
                    && name == "inspect"
                    && signature == &Type::function(vec![], Type::I32)),
            "{target}"
        );
    }
    assert!(
        !analysis
            .declared_trait_members(&Type::I32)
            .iter()
            .any(|(_, name, _)| name == "inspect")
    );
}

#[test]
fn trait_impl_targets_orphan_locality_follows_declared_wrappers() {
    let foreign = include_str!("fixtures/trait_impl_targets/foreign.rils");
    for (target, allowed) in [
        ("Local", true),
        ("&Local", true),
        ("&mut Local", true),
        ("Box<Local>", true),
        ("Box<Box<Local>>", true),
        ("Vec<Local>", false),
        ("Option<Local>", false),
        ("(Local, i32)", false),
        ("[Local; 2]", false),
        ("i32", false),
        ("&i32", false),
        ("Box<i32>", false),
    ] {
        let source = foreign.replace("TARGET", target);
        let result = analyze_program(&parse(lex(&source).unwrap()).unwrap());
        assert_eq!(
            result
                .diagnostics
                .iter()
                .all(|d| !d.message.contains("orphan")
                    && !d.message.contains("already implemented")
                    && !d.message.contains("inherent impl requires")),
            allowed,
            "{target}: {:?}",
            result.diagnostics
        );
    }
    let local_argument = include_str!("fixtures/trait_impl_targets/locality.rils");
    for (header, target, allowed) in [
        ("impl", "i32", true),
        ("impl<T>", "Vec<T>", true),
        ("impl<T>", "Box<T>", false),
        ("impl<T>", "&T", false),
        ("impl<T>", "&Vec<T>", true),
    ] {
        let source = local_argument
            .replace("TARGET", target)
            .replace("impl core", &format!("{header} core"));
        let result = analyze_program(&parse(lex(&source).unwrap()).unwrap());
        assert_eq!(
            result
                .diagnostics
                .iter()
                .all(|d| !d.message.contains("orphan")
                    && !d.message.contains("already implemented")
                    && !d.message.contains("inherent impl requires")),
            allowed,
            "{header} for {target}: {:?}",
            result.diagnostics
        );
    }
}

#[test]
fn trait_impl_targets_overlap_preserves_repeated_parameters() {
    let fixture = include_str!("fixtures/trait_impl_targets/overlap.rils");
    for (element, argument, overlaps) in [
        ("i32", "i32", true),
        ("bool", "i32", false),
        ("i32", "bool", false),
    ] {
        let source = fixture
            .replace("ELEMENT", element)
            .replace("ARGUMENT", argument);
        let result = analyze_program(&parse(lex(&source).unwrap()).unwrap());
        assert_eq!(
            !result
                .diagnostics
                .iter()
                .all(|d| !d.message.contains("orphan")
                    && !d.message.contains("already implemented")
                    && !d.message.contains("inherent impl requires")),
            overlaps,
            "{source}: {:?}",
            result.diagnostics
        );
    }
}

#[test]
fn trait_impl_targets_inherent_impls_require_a_local_nominal_type() {
    let fixture = include_str!("fixtures/trait_impl_targets/inherent.rils");
    for (target, allowed) in [
        ("Local", true),
        ("i32", false),
        ("bool", false),
        ("Vec<i32>", false),
        ("Box<Local>", false),
        ("&Local", false),
    ] {
        let source = fixture.replace("TARGET", target);
        let result = analyze_program(&parse(lex(&source).unwrap()).unwrap());
        assert_eq!(
            result
                .diagnostics
                .iter()
                .all(|d| !d.message.contains("orphan")
                    && !d.message.contains("already implemented")
                    && !d.message.contains("inherent impl requires")),
            allowed,
            "{target}: {:?}",
            result.diagnostics
        );
    }
}
