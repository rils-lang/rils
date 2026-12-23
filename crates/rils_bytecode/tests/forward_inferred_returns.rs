use rils_bytecode::{BytecodeModule, compile};

#[test]
fn forward_inferred_return_mismatches_are_rejected_in_interpreter_and_compiler() {
    let cases = [
        r#"
struct Config { term: string }
impl Config {
    pub fn grep(&self, res: Result<string, string>) -> Result<(), string> {
        match res {
            Ok(content) => run_grep_content(&self.term, content),
            Err(err) => Err(err),
        }
    }
}
fn run_grep_content(term: &str, content: string) {
    let _ = (term, content);
}
let c = Config { term: "hi".to_string() };
c.grep(Ok("hi".to_string())).is_ok()
"#,
        r#"
struct Worker { id: i32 }
impl Worker {
    pub fn run(&self, res: Result<i32, string>) -> Result<(), string> {
        match res {
            Ok(_) => self.side_effect(),
            Err(err) => Err(err),
        }
    }
    fn side_effect(&self) {
        let _ = self.id;
    }
}
let w = Worker { id: 1 };
w.run(Ok(1)).is_ok()
"#,
    ];

    for source in cases {
        let interpreted = rils_runtime::eval_value(source)
            .expect_err("interpreter must reject mismatched forward-inferred unit return");
        assert!(
            interpreted
                .to_string()
                .contains("match arm expects `Result<(), string>`, found `()`"),
            "unexpected interpreter error: {interpreted}"
        );
        let compiled = compile(source)
            .err()
            .expect("compiler must reject mismatched forward-inferred unit return");
        assert!(
            compiled
                .message
                .contains("match arm expects `Result<(), string>`, found `()`"),
            "unexpected compiler error: {compiled}"
        );
    }
}

#[test]
fn valid_forward_inferred_return_chains_agree_across_backends() {
    let source = r#"
struct Calc { base: i32 }
impl Calc {
    pub fn total(&self) -> i32 {
        self.step() + Calc::bonus() + top_a()
    }
    fn step(&self) {
        self.base
    }
    fn bonus() {
        2
    }
}
fn top_a() { top_b() }
fn top_b() { top_c() }
fn top_c() { 30 }

let c = Calc { base: 10 };
c.total()
"#;
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for (backend, value) in [
        ("interpreter", interpreted),
        ("vm", compiled.execute_value().unwrap()),
        ("reloaded vm", loaded.execute_value().unwrap()),
    ] {
        assert_eq!(value.get_cloned::<i32>(), Ok(42), "{backend}");
    }
}
