use rils_frontend::{analysis::analyze_program, lex, parse};

fn diagnostics(source: &str) -> Vec<String> {
    let program = parse(lex(source).unwrap()).unwrap();
    analyze_program(&program)
        .diagnostics
        .into_iter()
        .map(|diagnostic| diagnostic.message)
        .collect()
}

#[test]
fn frontend_accepts_macro_delimiters_and_builtins_with_clean_hygiene() {
    let source = include_str!("fixtures/macro_delimiters_and_builtins.rils");
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    assert!(
        analysis.diagnostics.is_empty(),
        "unexpected diagnostics: {:?}",
        analysis.diagnostics
    );

    // Synthetic `#rils_*` locals/callees must never leak into symbols, visible names, or inlay hints.
    assert!(
        analysis
            .symbols
            .iter()
            .all(|symbol| !symbol.name.starts_with("#rils_")),
        "synthetic macro symbol leaked: {:?}",
        analysis
            .symbols
            .iter()
            .filter(|s| s.name.starts_with("#rils_"))
            .collect::<Vec<_>>()
    );
    for needle in ["assert_eq!(s", "assert_ne! {", "vec![7; 4]", "matches!(opt"] {
        let offset = source.find(needle).unwrap();
        let visible = analysis.visible_names(rils_frontend::SourceId::UNKNOWN, offset);
        assert!(
            visible.iter().all(|name| !name.name.starts_with("#rils_")),
            "synthetic macro name leaked into visible_names at `{needle}`: {visible:?}"
        );
        assert!(
            analysis
                .inlay_hints
                .iter()
                .all(|hint| !(offset..offset + needle.len()).contains(&hint.position)),
            "unexpected inlay hint inside `{needle}`: {:?}",
            analysis.inlay_hints
        );
    }
}

#[test]
fn frontend_reports_type_borrow_and_format_errors_in_builtin_macros() {
    let cases = [
        (
            "vec repeat requires Clone",
            r#"
            struct NonClone { value: i32 }
            fn f() { let _v = vec![NonClone { value: 1 }; 3]; }
            "#,
            "Clone",
        ),
        (
            "vec repeat rejects mutable reference",
            r#"
            fn f() {
                let mut x = 1;
                let _v = vec![&mut x; 2];
            }
            "#,
            "clone a mutable reference",
        ),
        (
            "vec repeat generic requires Clone bound",
            r#"
            fn f<T>(x: T) -> Vec<T> { vec![x; 2] }
            "#,
            "Clone",
        ),
        (
            "vec repeat count must be usize",
            r#"
            fn f() { let _v = vec![1; "bad"]; }
            "#,
            "usize",
        ),
        (
            "empty vec without context fails type inference",
            r#"
            fn f() { let _v = vec![]; }
            "#,
            "cannot infer",
        ),
        (
            "vec repeat reference cannot escape local scope",
            r#"
            fn bad() -> Vec<&i32> {
                let local = 1;
                vec![&local; 2]
            }
            "#,
            "references cannot be returned",
        ),
        (
            "shared temporary borrow cannot escape local scope",
            r#"
            fn bad() -> &i32 {
                &(1 + 2)
            }
            "#,
            "references cannot be returned",
        ),
        (
            "assert_eq mismatched types",
            r#"
            fn f() { assert_eq!(1i32, "hi"); }
            "#,
            "PartialEq",
        ),
        (
            "assert_eq requires PartialEq",
            r#"
            #[derive(Debug)]
            struct NoEq { value: i32 }
            fn f() { assert_eq!(NoEq { value: 1 }, NoEq { value: 1 }); }
            "#,
            "PartialEq",
        ),
        (
            "assert_eq requires Debug",
            r#"
            #[derive(PartialEq)]
            struct NoDebug { value: i32 }
            fn f() { assert_eq!(NoDebug { value: 1 }, NoDebug { value: 1 }); }
            "#,
            "Debug",
        ),
        (
            "assert_eq custom message checks format traits",
            r#"
            struct NoDisplay { value: i32 }
            fn f() { assert_eq!(1, 1, "bad {}", NoDisplay { value: 1 }); }
            "#,
            "Display",
        ),
        (
            "assert_eq preserves exclusive borrow rules across operands",
            r#"
            fn f() {
                let mut x = 1;
                assert_eq!(x, { x = 2; 2 });
            }
            "#,
            "cannot assign",
        ),
        (
            "matches guard must be bool",
            r#"
            fn f(opt: Option<i32>) -> bool {
                matches!(opt, Some(x) if x)
            }
            "#,
            "bool",
        ),
        (
            "matches guard cannot move non-Copy binding",
            r#"
            fn f(opt: Option<string>) -> bool {
                matches!(opt, Some(s) if { let _moved = s; true })
            }
            "#,
            "guard",
        ),
    ];

    for (label, source, needle) in cases {
        let errors = diagnostics(source);
        assert!(
            errors.iter().any(|message| message.contains(needle)),
            "case `{label}` expected diagnostic containing `{needle}`, got {errors:?}"
        );
    }
}
