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
