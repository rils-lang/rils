const assert = require("node:assert/strict");
const test = require("node:test");
const { provideInlayHints } = require("../out/test/inlay-hints");

test("adjacent builtin hint parts carry their own tooltip and open only on click", async () => {
  const label = [": ", "HashSet", "<", "i32", ">"].map(value => ({ value }));
  const targets = ["HashSet.rils", "i32.md"].map((name, i) => ({
    uri: { scheme: "rils-stdlib", path: "/" + name }, range: { start: i, end: i + 1 },
  }));
  [label[1], label[3]].forEach((part, i) => {
    part.tooltip = { value: part.value };
    part.location = targets[i];
  });
  const source = { value: "Local", location: { uri: { scheme: "file" } } };
  const hints = [{ label }, { label: [source] }];
  await provideInlayHints({}, {}, {}, async () => hints);
  for (const [i, part] of [label[1], label[3]].entries()) {
    assert.equal(part.location, undefined);
    assert.equal(part.tooltip.value, part.value);
    assert.deepEqual(part.command.arguments, [targets[i].uri, { selection: targets[i].range }]);
    assert.equal(part.command.command, "vscode.open");
  }
  assert.deepEqual(label[2], { value: "<" });
  assert.equal(source.location.uri.scheme, "file");
});
