"use strict";

const fs = require("node:fs");
const path = require("node:path");

const root = path.resolve(__dirname, "..");
const repositoryRoot = path.resolve(root, "..", "..");
for (const file of [
  "package.json",
  "language-configuration.json",
  "syntaxes/rils.tmLanguage.json",
]) {
  JSON.parse(fs.readFileSync(path.join(root, file), "utf8"));
}

const manifest = JSON.parse(fs.readFileSync(path.join(root, "package.json"), "utf8"));
const lockfile = JSON.parse(fs.readFileSync(path.join(root, "package-lock.json"), "utf8"));
const cargoManifest = fs.readFileSync(path.join(repositoryRoot, "Cargo.toml"), "utf8");
const grammar = fs.readFileSync(
  path.join(root, "syntaxes/rils.tmLanguage.json"),
  "utf8",
);
const cargoVersion = cargoManifest.match(/^version\s*=\s*"([^"]+)"/m)?.[1];
const bundledExtension = path.join(root, manifest.main);
const fieldVisibility = JSON.parse(grammar).repository.keywords.patterns.find(
  (pattern) => pattern.name === "meta.visibility.rils",
);
for (const source of ["pub(crate)", "pub ( crate )", "pub(super)", "pub(self)", "pub(in crate::area)", "pub(in super::super)"]) {
  const match = new RegExp(fieldVisibility.match, "u").exec(source);
  if (match?.[0] !== source || match[1] !== "pub") {
    throw new Error(`Visibility highlighting does not recognize ${source}.`);
  }
}

if (!fs.existsSync(bundledExtension)) {
  throw new Error(`Bundled extension was not generated: ${bundledExtension}`);
}

if (!cargoVersion) {
  throw new Error("Could not read the Rils version from Cargo.toml.");
}
if (manifest.version !== cargoVersion) {
  throw new Error(
    `Extension version ${manifest.version} does not match Rils ${cargoVersion}.`,
  );
}
if (
  lockfile.version !== manifest.version ||
  lockfile.packages?.[""]?.version !== manifest.version
) {
  throw new Error("package-lock.json does not match the extension version.");
}

for (const requiredSyntax of [
  '"#characters"',
  "constant.numeric.float.rils",
  "HashMap|HashSet",
  "derive|Default",
  "constant.other.symbol.enum.rils",
  "keyword.other.self.rils",
]) {
  if (!grammar.includes(requiredSyntax)) {
    throw new Error(`TextMate grammar is missing support for ${requiredSyntax}.`);
  }
}

new Function(fs.readFileSync(bundledExtension, "utf8"));
const callPattern = JSON.parse(grammar).repository.functions.patterns.find(
  (pattern) => pattern.name === "entity.name.function.call.rils",
);
const callRegex = new RegExp(callPattern.match, "u");
for (const source of ["make()", "make::<bool>()", "factory::<Vec<i32>>"]) {
  if (!callRegex.test(source)) {
    throw new Error(`Function highlighting does not recognize ${source}.`);
  }
}
console.log("VS Code extension files are valid.");

const traitHeader = JSON.parse(grammar).repository.declarations.patterns.find(
  (pattern) => pattern.name === "meta.declaration.trait.rils",
);
for (const source of [
  "trait Ordered<Rhs>: core::cmp::PartialOrd<Rhs> {",
  "trait Nested<T>: Parent<Vec<T>> + Clone {",
]) {
  if (!new RegExp(traitHeader.begin, "u").test(source) ||
      !new RegExp(traitHeader.end, "u").test(source) ||
      !traitHeader.patterns.some((pattern) => pattern.include === "#qualified-paths")) {
    throw new Error(`Trait highlighting does not recognize ${source}.`);
  }
}
