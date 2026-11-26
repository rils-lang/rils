import * as vscode from "vscode";
import type { LanguageClient, Range } from "vscode-languageclient/node";

export function registerBuiltinDocuments(context: vscode.ExtensionContext, client: LanguageClient): void {
  const scheme = "rils-stdlib";
  const declarations = new Map<string, vscode.Range>();
  context.subscriptions.push(
    vscode.workspace.registerTextDocumentContentProvider(scheme, {
      async provideTextDocumentContent(uri, token) {
        const page = await client.sendRequest<{text: string; selection: Range}>(
          "rils/builtinDocument", { path: uri.path }, token,
        );
        declarations.set(uri.path, client.protocol2CodeConverter.asRange(page.selection));
        return page.text;
      },
    }),
    // VS Code asks for the definition at the inlay part's target position.
    vscode.languages.registerDefinitionProvider({ scheme }, {
      provideDefinition(document, position) {
        const name = declarations.get(document.uri.path);
        if (name?.contains(position)) return new vscode.Location(document.uri, name);
      },
    }),
  );
}
