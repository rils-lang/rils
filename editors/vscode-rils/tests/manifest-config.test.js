const assert = require("node:assert/strict");
const path = require("node:path");
const test = require("node:test");
const { hostManifestProjects } = require("../out/test/manifest-config");

test("keeps overrides scoped to their project and delegates default discovery", () => {
  const first = path.resolve("one");
  const second = path.resolve("two");
  const external = path.resolve("external", "host.rilshm");
  assert.deepEqual(hostManifestProjects([
    { uri: "file:///one", fsPath: first, configured: " local.rilshm " },
    { uri: "file:///two", fsPath: second, configured: external },
    { uri: "file:///default", fsPath: path.resolve("default"), configured: " " },
  ]), [
    { projectUri: "file:///one", hostManifestPaths: [path.join(first, "local.rilshm")] },
    { projectUri: "file:///two", hostManifestPaths: [external] },
  ]);
});

test("a shared manifest retains both project owners", () => {
  const shared = path.resolve("shared.rilshm");
  assert.deepEqual(hostManifestProjects(["one", "two"].map(name => ({
    uri: `file:///${name}`, fsPath: path.resolve(name), configured: shared,
  }))).map(project => project.projectUri), ["file:///one", "file:///two"]);
  assert.deepEqual(hostManifestProjects([]), []);
});
