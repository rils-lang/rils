use rils_bytecode::{BytecodeHost, BytecodeModule, compile};

#[test]
fn std_env_agrees_across_interpreter_vm_and_reloaded_bytecode() {
    let source = r#"
use std::collections::HashMap;
use std::env::{self, VarError};

let args_fn = std::env::args;
let args = args_fn();
let direct_args = env::args();

let ok_var = env::var("RILS_TEST_KEY");
let missing_var = env::var("RILS_MISSING_KEY");

let all_vars = env::vars();
let cwd = env::current_dir();
let tmp = env::temp_dir();

let e1 = VarError::NotPresent;
let e2 = e1;
let e3 = VarError::NotUnicode;
let mut counts: HashMap<VarError, i32> = HashMap::new();
counts.insert(e1, 1);
counts.insert(e3, 2);

let disp_present = format!("{}", e1);
let dbg_present = format!("{:?}", e2);
let disp_unicode = format!("{}", e3);
let dbg_unicode = format!("{:?}", e3);

assert!(args == direct_args);
assert!(args.len() == 3usize);
assert!(args[0] == "app.rils");
assert!(args[1] == "--pattern");
assert!(args[2] == "foo");
assert!(ok_var == Ok("hello".to_string()));
assert!(missing_var == Err(VarError::NotPresent));
assert!(all_vars.len() == 2usize);
assert!(all_vars[0] == ("ALPHA".to_string(), "1".to_string()));
assert!(all_vars[1] == ("RILS_TEST_KEY".to_string(), "hello".to_string()));
assert!(match cwd { Ok(path) => !path.is_empty(), Err(_) => false });
assert!(!tmp.is_empty());
assert!(e1 == e2);
assert!(e1 != e3);
assert!(counts.get_cloned(&VarError::NotPresent) == Some(1));
assert!(counts.get_cloned(&VarError::NotUnicode) == Some(2));
assert!(disp_present == "environment variable not found");
assert!(dbg_present == "NotPresent");
assert!(disp_unicode == "environment variable was not valid unicode");
assert!(dbg_unicode == "NotUnicode");
true
"#;

    let mut engine = rils_runtime::Engine::new();
    engine.set_args(["app.rils", "--pattern", "foo"]);
    engine.set_env_vars([("RILS_TEST_KEY", "hello"), ("ALPHA", "1")]);
    let interpreted = engine
        .eval_value(source)
        .unwrap_or_else(|error| panic!("interpreter rejected std::env: {error}"));

    let compiled =
        compile(source).unwrap_or_else(|error| panic!("compiler rejected std::env: {error}"));
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();

    let mut host = BytecodeHost::standard();
    host.enable_standard_env().unwrap();
    host.set_args(["app.rils", "--pattern", "foo"]);
    host.set_env_vars([("RILS_TEST_KEY", "hello"), ("ALPHA", "1")]);

    let vm_value = compiled
        .execute_value_with_host(&host)
        .unwrap_or_else(|error| panic!("vm rejected std::env: {error}"));
    let loaded_value = loaded
        .execute_value_with_host(&host)
        .unwrap_or_else(|error| panic!("reloaded vm rejected std::env: {error}"));

    for (backend, value) in [
        ("interpreter", interpreted),
        ("vm", vm_value),
        ("reloaded vm", loaded_value),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true), "{backend}");
    }

    // Clearing overrides restores default behavior cleanly without panicking.
    engine.clear_args();
    engine.clear_env_vars();
    host.clear_args();
    host.clear_env_vars();
    let check_cleared = "std::env::var(\"RILS_TEST_KEY\") == Err(std::env::VarError::NotPresent)";
    assert_eq!(
        engine
            .eval_value(check_cleared)
            .unwrap()
            .get_cloned::<bool>(),
        Ok(true)
    );
    assert_eq!(
        compile(check_cleared)
            .unwrap()
            .execute_value_with_host(&host)
            .unwrap()
            .get_cloned::<bool>(),
        Ok(true)
    );
}

#[test]
fn std_env_capability_is_denied_by_default_in_bytecode_host() {
    for source in [
        "std::env::args().len()",
        "std::env::var(\"PATH\").is_ok()",
        "std::env::vars().len()",
        "std::env::current_dir().is_ok()",
        "std::env::temp_dir().len()",
    ] {
        let compiled = compile(source).unwrap();
        let error = compiled
            .execute_value()
            .expect_err(&format!("default host must deny `{source}`"))
            .to_string();
        assert!(
            error.contains("capability `std::env`") && error.contains("not authorized"),
            "`{source}` unexpected error: {error}"
        );
    }
}
