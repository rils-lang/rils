const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const test = require("node:test");

test("TextMate macro invocation rule highlights (), [], and {} delimiters", () => {
  const grammarPath = path.join(__dirname, "..", "syntaxes", "rils.tmLanguage.json");
  const grammar = JSON.parse(fs.readFileSync(grammarPath, "utf8"));
  const macroRule = grammar.repository.functions.patterns.find(
    rule => rule.name === "entity.name.function.preprocessor.rils"
  );
  assert.ok(macroRule, "macro invocation rule must exist");
  const pattern = new RegExp(macroRule.match, "u");

  for (const [sample, expected] of [
    ["println!(\"hi\")", "println"],
    ["vec![1, 2, 3]", "vec"],
    ["vec![0; 4]", "vec"],
    ["matches!(opt, Some(1))", "matches"],
    ["assert_eq!(a, b)", "assert_eq"],
    ["assert_ne!{ a, b }", "assert_ne"],
    ["custom_macro ! [x]", "custom_macro"],
  ]) {
    const match = sample.match(pattern);
    assert.ok(match, `expected macro rule to match \`${sample}\``);
    assert.equal(match[0], expected);
  }

  for (const sample of ["plain_call(1)", "!flag", "a != b", "let x = [1, 2];"]) {
    assert.equal(sample.match(pattern), null, `should not match \`${sample}\``);
  }
});

test("TextMate string and char rules highlight raw strings, hex/unicode escapes, and line continuations", () => {
  const grammarPath = path.join(__dirname, "..", "syntaxes", "rils.tmLanguage.json");
  const grammar = JSON.parse(fs.readFileSync(grammarPath, "utf8"));
  const [rawRule, stringRule] = grammar.repository.strings.patterns;
  const [charRule] = grammar.repository.characters.patterns;

  assert.equal(rawRule.name, "string.quoted.double.raw.rils");
  assert.equal(rawRule.end, "(\")(\\2)");
  const rawBegin = new RegExp(rawRule.begin, "u");
  for (const [sample, hashes] of [
    ['r"hello"', ""],
    ['let s = r#"hello "world""#;', "#"],
    ['r##"a "# b"##', "##"],
  ]) {
    const match = sample.match(rawBegin);
    assert.ok(match, `expected raw string rule to match \`${sample}\``);
    assert.equal(match[1], "r");
    assert.equal(match[2], hashes);
    assert.equal(match[3], '"');
  }
  for (const sample of ['foo_r"not raw"', 'bar"not raw"', "let r = 1;", "r#ident"]) {
    assert.equal(sample.match(rawBegin), null, `should not match raw string in \`${sample}\``);
  }

  const stringEscape = new RegExp(
    `^(?:${stringRule.patterns.find(r => r.name === "constant.character.escape.rils").match})$`,
    "u"
  );
  const lineContinuation = new RegExp(
    stringRule.patterns.find(r => r.name === "constant.character.escape.line-continuation.rils").match,
    "u"
  );
  const charEscape = new RegExp(
    `^(?:${charRule.patterns.find(r => r.name === "constant.character.escape.rils").match})$`,
    "u"
  );

  for (const valid of [
    "\\n",
    "\\r",
    "\\t",
    "\\0",
    "\\00",
    "\\000",
    "\\07",
    "\\33",
    "\\033",
    "\\101",
    "\\177",
    "\\'",
    '\\"',
    "\\\\",
    "\\x00",
    "\\x41",
    "\\x7f",
    "\\x7F",
    "\\u{0}",
    "\\u{41}",
    "\\u{000041}",
    "\\u{1_F600}",
    "\\u{10FFFF}",
  ]) {
    assert.ok(stringEscape.test(valid), `string escape should accept \`${valid}\``);
    assert.ok(charEscape.test(valid), `char escape should accept \`${valid}\``);
  }

  for (const invalid of [
    "\\200",
    "\\377",
    "\\8",
    "\\9",
    "\\x80",
    "\\xFF",
    "\\x4",
    "\\x",
    "\\u{}",
    "\\u{_41}",
    "\\u{1234567}",
    "\\u41",
    "\\q",
  ]) {
    assert.equal(stringEscape.test(invalid), false, `string escape should reject \`${invalid}\``);
    assert.equal(charEscape.test(invalid), false, `char escape should reject \`${invalid}\``);
  }

  assert.ok(lineContinuation.test("hello \\"), "backslash at EOL should match line continuation");
  assert.equal(lineContinuation.test("hello \\ "), false, "trailing space after backslash must not match line continuation");
  assert.equal(
    charRule.patterns.some(r => r.name === "constant.character.escape.line-continuation.rils"),
    false,
    "char literals must not allow line continuation"
  );
});

test("TextMate rules highlight conversion/collection traits and method turbofish", () => {
  const grammarPath = path.join(__dirname, "..", "syntaxes", "rils.tmLanguage.json");
  const grammar = JSON.parse(fs.readFileSync(grammarPath, "utf8"));
  const builtinTypesRule = grammar.repository.types.patterns.find(
    rule => rule.name === "entity.name.type.rils" && rule.match.includes("Iterator")
  );
  assert.ok(builtinTypesRule, "builtin type/trait rule must exist");
  const typePattern = new RegExp(builtinTypesRule.match, "u");
  for (const name of [
    "From",
    "Into",
    "TryFrom",
    "TryInto",
    "FromIterator",
    "Extend",
    "convert",
    "iter",
    "env",
    "process",
    "VarError",
    "Command",
    "Child",
    "ExitStatus",
    "Output",
    "Stdio",
    "time",
    "Duration",
    "Instant",
    "SystemTime",
    "SystemTimeError",
    "path",
    "PathBuf",
  ]) {
    assert.ok(typePattern.test(name), `builtin trait/module \`${name}\` should be highlighted`);
  }

  const memberRule = grammar.repository.functions.patterns.find(
    rule => rule.name === "entity.name.function.member.rils"
  );
  assert.ok(memberRule, "member call rule must exist");
  const memberPattern = new RegExp(memberRule.match, "u");
  for (const [sample, expected] of [
    ["iter.collect::<Vec<i32>>()", "collect"],
    ["iter.collect :: <HashSet<string>>()", "collect"],
    ["x.into()", "into"],
  ]) {
    const match = sample.match(memberPattern);
    assert.ok(match, `expected member rule to match \`${sample}\``);
    assert.equal(match[0], expected);
  }
});

test("TextMate number rules highlight hex, octal, binary, and underscore-separated literals", () => {
  const grammarPath = path.join(__dirname, "..", "syntaxes", "rils.tmLanguage.json");
  const grammar = JSON.parse(fs.readFileSync(grammarPath, "utf8"));
  const byName = name =>
    new RegExp(
      `^(?:${grammar.repository.numbers.patterns.find(rule => rule.name === name).match})$`,
      "u"
    );

  const hex = byName("constant.numeric.hex.rils");
  const octal = byName("constant.numeric.octal.rils");
  const binary = byName("constant.numeric.binary.rils");
  const float = byName("constant.numeric.f64.rils");
  const integer = byName("constant.numeric.integer.rils");

  for (const sample of ["0x0", "0x1b", "0XFF_u8", "0xdead_beef_u32", "0x_10i32"]) {
    assert.ok(hex.test(sample), `hex rule should accept \`${sample}\``);
  }
  for (const sample of ["0x", "0x_", "0x1g"]) {
    assert.equal(hex.test(sample), false, `hex rule should reject \`${sample}\``);
  }

  for (const sample of ["0o0", "0o33", "0O755", "0o755_u32", "0o_200i16"]) {
    assert.ok(octal.test(sample), `octal rule should accept \`${sample}\``);
  }
  for (const sample of ["0o", "0o_", "0o8", "0o78"]) {
    assert.equal(octal.test(sample), false, `octal rule should reject \`${sample}\``);
  }

  for (const sample of ["0b0", "0b1010_0101", "0B1111_0000_u8", "0b_1isize"]) {
    assert.ok(binary.test(sample), `binary rule should accept \`${sample}\``);
  }
  for (const sample of ["0b", "0b_", "0b2", "0b102"]) {
    assert.equal(binary.test(sample), false, `binary rule should reject \`${sample}\``);
  }

  for (const sample of ["1_000_000", "42_u64", "1_2_3i32"]) {
    assert.ok(integer.test(sample), `integer rule should accept \`${sample}\``);
  }
  for (const sample of ["1_000.25_5", "1_000.5_f32", "3.14_15f64"]) {
    assert.ok(float.test(sample), `float rule should accept \`${sample}\``);
  }
});

test("TextMate path rules leave crate, super, and self to keyword highlighting", () => {
  const grammarPath = path.join(__dirname, "..", "syntaxes", "rils.tmLanguage.json");
  const grammar = JSON.parse(fs.readFileSync(grammarPath, "utf8"));
  const namespaceRule = grammar.repository["qualified-paths"].patterns.find(
    rule => rule.name === "entity.name.namespace.rils"
  );
  assert.ok(namespaceRule, "namespace rule must exist");
  const namespacePattern = new RegExp(namespaceRule.match, "gu");

  const matchAll = sample => Array.from(sample.matchAll(namespacePattern), m => m[0]);
  assert.deepEqual(
    matchAll("pub use crate::alpha_color::{AlphaColor, OpaqueColor, PremulColor};"),
    ["alpha_color"]
  );
  assert.deepEqual(matchAll("use super::color_space::Srgb;"), ["color_space"]);
  assert.deepEqual(matchAll("use self::deep::from_deep;"), ["deep"]);
  assert.deepEqual(matchAll("use crate_util::super_mod::self_ref::Item;"), [
    "crate_util",
    "super_mod",
    "self_ref",
  ]);

  const keywordRule = grammar.repository.keywords.patterns.find(
    rule => rule.name === "keyword.control.rils"
  );
  const selfRule = grammar.repository.keywords.patterns.find(
    rule => rule.name === "keyword.other.self.rils"
  );
  assert.ok(new RegExp(keywordRule.match, "u").test("crate"));
  assert.ok(new RegExp(keywordRule.match, "u").test("super"));
  assert.ok(new RegExp(selfRule.match, "u").test("self"));
});

test("TextMate operator and trait rules highlight bitwise operators and core::ops traits", () => {
  const grammarPath = path.join(__dirname, "..", "syntaxes", "rils.tmLanguage.json");
  const grammar = JSON.parse(fs.readFileSync(grammarPath, "utf8"));
  const opRule = grammar.repository.operators.patterns.find(
    rule => rule.name === "keyword.operator.rils"
  );
  const typeRule = grammar.repository.types.patterns.find(
    rule => rule.name === "entity.name.type.rils"
  );
  assert.ok(opRule && typeRule);
  const opPattern = new RegExp(opRule.match, "u");
  for (const op of ["&", "|", "^", "!"]) {
    assert.ok(opPattern.test(op), `expected operator rule to match \`${op}\``);
  }
  const typePattern = new RegExp(typeRule.match, "u");
  for (const traitName of ["BitAnd", "BitOr", "BitXor", "Shl", "Shr"]) {
    assert.ok(typePattern.test(traitName), `expected type rule to match \`${traitName}\``);
  }
});

test("TextMate comment rules highlight outer /// and inner //! doc comments while excluding ////", () => {
  const grammarPath = path.join(__dirname, "..", "syntaxes", "rils.tmLanguage.json");
  const grammar = JSON.parse(fs.readFileSync(grammarPath, "utf8"));
  const commentRules = grammar.repository.comments.patterns;
  const docRule = commentRules.find(rule => rule.name === "comment.line.documentation.rils");
  const lineRule = commentRules.find(rule => rule.name === "comment.line.double-slash.rils");
  assert.ok(docRule && lineRule);
  const docPattern = new RegExp(`^(?:${docRule.match})$`, "u");
  const linePattern = new RegExp(`^(?:${lineRule.match})$`, "u");

  for (const sample of ["/// Outer doc", "///", "//! Inner doc", "//!"]) {
    assert.ok(docPattern.test(sample), `expected doc comment rule to match \`${sample}\``);
  }
  for (const sample of ["//// Four slashes", "///// Five slashes", "// Regular comment"]) {
    assert.equal(
      docPattern.test(sample),
      false,
      `doc comment rule must not match \`${sample}\``
    );
    assert.ok(linePattern.test(sample), `line comment rule should match \`${sample}\``);
  }

  const codeblockRules = commentRules.filter(rule => rule.name === "meta.doc.codeblock.rils");
  assert.equal(codeblockRules.length, 2, "expected outer /// and inner //! doc codeblock rules");
  const [outerBlock, innerBlock] = codeblockRules;
  const outerBegin = new RegExp(outerBlock.begin, "u");
  const outerEnd = new RegExp(outerBlock.end, "u");
  const innerBegin = new RegExp(innerBlock.begin, "u");
  const innerEnd = new RegExp(innerBlock.end, "u");

  for (const sample of ["/// ```", "  /// ```rils", "/// ``` rils  "]) {
    assert.ok(outerBegin.test(sample), `outer codeblock begin should match \`${sample}\``);
  }
  for (const sample of ["/// ```json", "//// ```", "//! ```"]) {
    assert.equal(outerBegin.test(sample), false, `outer codeblock begin must not match \`${sample}\``);
  }
  assert.ok(outerEnd.test("/// ```"), "outer codeblock end should close on `/// ``` `");
  assert.ok(outerEnd.test("pub fn foo() {}"), "outer codeblock end should exit on non-doc line");
  assert.equal(outerEnd.test("/// let x = 1;"), false, "outer codeblock end must stay open on doc code line");

  for (const sample of ["//! ```", "//! ```rils", "  //! ``` rils"]) {
    assert.ok(innerBegin.test(sample), `inner codeblock begin should match \`${sample}\``);
  }
  assert.equal(innerBegin.test("//! ```toml"), false);
  assert.ok(innerEnd.test("//! ```"));
  assert.ok(innerEnd.test("pub mod dom;"));
  assert.equal(innerEnd.test("//! let doc = toml::parse(\"a = 1\");"), false);
});

test("TextMate fallback identifier rule highlights bare identifiers such as crate names", () => {
  const grammarPath = path.join(__dirname, "..", "syntaxes", "rils.tmLanguage.json");
  const grammar = JSON.parse(fs.readFileSync(grammarPath, "utf8"));
  assert.deepEqual(grammar.patterns[grammar.patterns.length - 1], {
    include: "#identifiers",
  });
  const [identRule] = grammar.repository.identifiers.patterns;
  assert.equal(identRule.name, "variable.other.rils");
  const identPattern = new RegExp(`^(?:${identRule.match})$`, "u");
  for (const sample of ["toml", "json", "cli", "manifest", "_tmp_1"]) {
    assert.ok(identPattern.test(sample), `identifier rule should match \`${sample}\``);
  }
});

test("TextMate declaration keyword rule highlights `move` closures", () => {
  const grammarPath = path.join(__dirname, "..", "syntaxes", "rils.tmLanguage.json");
  const grammar = JSON.parse(fs.readFileSync(grammarPath, "utf8"));
  const declRule = grammar.repository.keywords.patterns.find(
    rule => rule.name === "keyword.declaration.rils"
  );
  assert.ok(declRule, "declaration keyword rule must exist");
  const declPattern = new RegExp(declRule.match, "u");
  assert.ok(declPattern.test("move |x| x + 1"), "`move` should highlight as declaration keyword");
  assert.ok(declPattern.test("move || 42"), "`move ||` should highlight as declaration keyword");
  assert.equal(declPattern.test("movement"), false, "`movement` must not match `move` keyword");
});
