import * as vscode from "vscode";
import {
  LanguageClient,
  LanguageClientOptions,
  ServerOptions,
  Trace,
  TransportKind,
} from "vscode-languageclient/node";
import { resolveServer } from "./server";
import { resolveHostManifestProjects } from "./manifests";
import { watchManifests } from "./watchers";
import { registerBuiltinDocuments } from "./builtin-documents";
import { provideInlayHints } from "./inlay-hints";

let client: LanguageClient | undefined;

export async function startClient(context: vscode.ExtensionContext): Promise<void> {
  const workspaceDirectory = vscode.workspace.workspaceFolders?.[0]?.uri.fsPath;
  const trace = vscode.workspace
    .getConfiguration("rils")
    .get<"off" | "messages" | "verbose">("server.trace", "off");
  const traceOutput = vscode.window.createOutputChannel("Rils LSP Trace", { log: true });
  context.subscriptions.push(traceOutput);
  const serverOptions: ServerOptions = {
    command: resolveServer(context),
    args: [],
    transport: TransportKind.stdio,
    options: workspaceDirectory ? { cwd: workspaceDirectory } : undefined,
  };
  const clientOptions: LanguageClientOptions = {
    traceOutputChannel: traceOutput,
    middleware: { provideInlayHints },
    documentSelector: [
      { scheme: "file", language: "rils" },
      { scheme: "untitled", language: "rils" },
    ],
    synchronize: {
      configurationSection: "rils",
    },
    initializationOptions: {
      builtinDocuments: true,
      hostManifestProjects: resolveHostManifestProjects(),
    },
  };

  client = new LanguageClient(
    "rilsAnalyzer",
    "Rils Analyzer",
    serverOptions,
    clientOptions,
  );
  await client.setTrace(
    trace === "verbose" ? Trace.Verbose : trace === "messages" ? Trace.Messages : Trace.Off,
  );
  traceOutput.appendLine(`Rils Analyzer command: ${serverOptions.command}`);
  context.subscriptions.push(client);
  registerBuiltinDocuments(context, client);
  watchManifests(context, client);
  await client.start();
}

export async function stopClient(): Promise<void> {
  if (client) {
    await client.stop();
    client = undefined;
  }
}
