"use strict";

const path = require("node:path");
const esbuild = require("esbuild");

const root = path.resolve(__dirname, "..");

esbuild.buildSync({
  entryPoints: [path.join(root, "src", "extension.ts")],
  outfile: path.join(root, "out", "extension.js"),
  bundle: true,
  external: ["vscode"],
  format: "cjs",
  platform: "node",
  target: "node20",
  minify: true,
  legalComments: "none",
  logLevel: "info",
});

esbuild.buildSync({
  entryPoints: ["manifest-config", "inlay-hints"].map(name => path.join(root, "src", name + ".ts")),
  outdir: path.join(root, "out", "test"),
  bundle: true,
  platform: "node",
  format: "cjs",
  target: "node20",
});
