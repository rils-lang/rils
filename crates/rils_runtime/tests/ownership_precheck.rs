use std::{cell::RefCell, path::PathBuf, rc::Rc};

use rils_runtime::{Engine, RilsError, SourceId, Value};

struct FailureCase {
    name: &'static str,
    script: &'static str,
    module: &'static str,
    diagnostic: &'static str,
    expression: &'static str,
    span_text: &'static str,
}

const CASES: [FailureCase; 2] = [
    FailureCase {
        name: "borrowed_callback",
        script: include_str!("fixtures/ownership_precheck/borrowed_callback.rils"),
        module: include_str!(
            "fixtures/ownership_precheck/borrowed_callback_project/src/invalid.rils"
        ),
        diagnostic: "bound method values cannot capture a local reference",
        expression: "offset.apply",
        span_text: "offset.apply",
    },
    FailureCase {
        name: "active_item",
        script: include_str!("fixtures/ownership_precheck/active_item.rils"),
        module: include_str!("fixtures/ownership_precheck/active_item_project/src/invalid.rils"),
        diagnostic: "cannot move `source` while it is referenced",
        expression: "source.into_iter().count()",
        span_text: "source",
    },
];

fn fixture(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/ownership_precheck")
        .join(path)
}

fn capturing_engine() -> (Engine, Rc<RefCell<Vec<String>>>) {
    let output = Rc::new(RefCell::new(Vec::new()));
    let captured = output.clone();
    let mut engine = Engine::new();
    engine.set_output_handler(move |text, _newline| {
        captured.borrow_mut().push(text.to_owned());
        Ok(())
    });
    (engine, output)
}

fn assert_diagnostic(error: &RilsError, source: &str, case: &FailureCase) {
    assert!(error.to_string().contains(case.diagnostic), "{error}");
    let start = source.find(case.expression).expect("fixture expression");
    assert_eq!(
        (error.span().start, error.span().end),
        (start, start + case.span_text.len()),
        "{}: {error}",
        case.name,
    );
    assert_eq!(
        &source[error.span().start..error.span().end],
        case.span_text,
    );
}

#[test]
fn eval_rejects_ordinary_ownership_errors_before_any_statement() {
    for case in &CASES {
        let (mut engine, output) = capturing_engine();
        let error = engine
            .eval_value(case.script)
            .expect_err("ordinary ownership errors must prevent execution");
        assert_diagnostic(&error, case.script, case);
        assert!(output.borrow().is_empty(), "{} executed output", case.name);
    }
}

#[test]
fn eval_file_preserves_ownership_diagnostic_source_and_has_no_side_effects() {
    for case in &CASES {
        for project in [false, true] {
            let (entry, error_path, source) = if project {
                let directory = format!("{}_project/src", case.name);
                (
                    fixture(&format!("{directory}/main.rils")),
                    fixture(&format!("{directory}/invalid.rils")),
                    case.module,
                )
            } else {
                let entry = fixture(&format!("{}.rils", case.name));
                (entry.clone(), entry, case.script)
            };
            let (mut engine, output) = capturing_engine();
            let error = engine
                .eval_file_value(entry)
                .expect_err("file ownership errors must prevent execution");
            assert_diagnostic(&error, source, case);
            assert_ne!(error.span().source, SourceId::UNKNOWN);
            let RilsError::Located {
                source_name,
                source: located_source,
                ..
            } = &error
            else {
                panic!("file diagnostic must identify its original source: {error:?}");
            };
            assert_eq!(
                PathBuf::from(source_name).canonicalize().unwrap(),
                error_path.canonicalize().unwrap(),
            );
            assert_eq!(located_source, source);
            assert!(
                output.borrow().is_empty(),
                "{} (project={project}) executed output",
                case.name,
            );
        }
    }
}

#[test]
fn ownership_precheck_preserves_valid_borrow_scopes_and_owned_callbacks() {
    let source = include_str!("fixtures/ownership_precheck/valid.rils");
    let expected = Value::from(rils_execution::value::native_bool(true));
    assert_eq!(Engine::new().eval_value(source).unwrap(), expected);
    assert_eq!(
        Engine::new()
            .eval_file_value(fixture("valid.rils"))
            .unwrap(),
        expected,
    );
}
