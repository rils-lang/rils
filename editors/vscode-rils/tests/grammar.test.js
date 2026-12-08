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
  for (const name of ["From", "Into", "TryFrom", "TryInto", "FromIterator", "Extend", "convert", "iter"]) {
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
