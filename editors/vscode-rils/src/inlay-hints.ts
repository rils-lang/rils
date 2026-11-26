import type { Middleware } from "vscode-languageclient/node";

/** Builtin parts already contain their full hover. Open the virtual document on click. */
export const provideInlayHints: NonNullable<Middleware["provideInlayHints"]> =
  async (document, range, token, next) => {
    const hints = await next(document, range, token);
    for (const hint of hints ?? []) {
      if (typeof hint.label === "string") continue;
      for (const part of hint.label) {
        const target = part.location;
        if (target?.uri.scheme !== "rils-stdlib" || !part.tooltip) continue;
        part.command = {
          title: "Go to Definition",
          command: "vscode.open",
          arguments: [target.uri, { selection: target.range }],
        };
        part.location = undefined;
      }
    }
    return hints;
  };
