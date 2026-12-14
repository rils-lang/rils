use rils_bytecode::{BytecodeModule, compile};

#[test]
fn string_escapes_and_raw_strings_match_across_interpreter_vm_and_reloaded_bytecode() {
    let source = include_str!("fixtures/string_escapes_and_raw_strings.rils");
    let interpreted = rils_runtime::eval_value(source)
        .unwrap_or_else(|error| panic!("interpreter rejected fixture: {error}"));
    let compiled =
        compile(source).unwrap_or_else(|error| panic!("compiler rejected fixture: {error}"));
    let bytes = compiled.to_bytes().expect("bytecode must serialize");
    let loaded = BytecodeModule::from_bytes(&bytes).expect("serialized bytecode must reload");

    for (backend, value) in [
        ("interpreter", interpreted),
        ("vm", compiled.execute_value().expect("vm must execute")),
        (
            "reloaded vm",
            loaded.execute_value().expect("reloaded vm must execute"),
        ),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true), "{backend}");
    }
}

#[test]
fn octal_escapes_and_radix_integer_literals_match_across_backends() {
    let source = r#"
let esc_str = "\033[91mred\033[0m";
let esc_hex = "\x1b[91mred\x1b[0m";
let esc_short = "\33[0m";
let esc_char: char = '\033';
let del_char: char = '\177';
let bell = "\07";
let trailing_zero = "\0330";
let trailing_eight = "\08";

let bin_u8: u8 = 0b1010_0101u8;
let oct_i32 = 0o33;
let oct_u32: u32 = 0O755_u32;
let hex_i32 = 0x1b;
let hex_u8: u8 = 0XFF_u8;
let min_bin: i8 = -0b1000_0000i8;
let min_oct: i8 = -0o200i8;
let min_hex: i8 = -0x80i8;
let dec_sep = 1_000_000;
let float_sep: f64 = 1_000.25_5f64;

assert!(esc_str == esc_hex);
assert!(esc_short == "\x1b[0m");
assert!(esc_char == '\x1b');
assert!(del_char == '\x7f');
assert!(bell == "\x07");
assert!(trailing_zero == "\x1b0");
assert!(trailing_eight == "\08");
assert!(bin_u8 == 165u8);
assert!(oct_i32 == 27);
assert!(oct_u32 == 493u32);
assert!(hex_i32 == 27);
assert!(hex_u8 == 255u8);
assert!(min_bin == -128i8);
assert!(min_oct == -128i8);
assert!(min_hex == -128i8);
assert!(dec_sep == 1000000);
assert!(float_sep == 1000.255f64);
true
"#;
    let interpreted = rils_runtime::eval_value(source)
        .unwrap_or_else(|error| panic!("interpreter rejected source: {error}"));
    let compiled =
        compile(source).unwrap_or_else(|error| panic!("compiler rejected source: {error}"));
    let bytes = compiled.to_bytes().expect("bytecode must serialize");
    let loaded = BytecodeModule::from_bytes(&bytes).expect("serialized bytecode must reload");

    for (backend, value) in [
        ("interpreter", interpreted),
        ("vm", compiled.execute_value().expect("vm must execute")),
        (
            "reloaded vm",
            loaded.execute_value().expect("reloaded vm must execute"),
        ),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true), "{backend}");
    }
}
