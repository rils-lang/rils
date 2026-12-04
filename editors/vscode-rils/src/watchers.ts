import * as path from "node:path";
import * as vscode from "vscode";
import { LanguageClient } from "vscode-languageclient/node";
import { resolveHostManifestProjects } from "./manifests";

export function watchManifests(context: vscode.ExtensionContext, client: LanguageClient): void {
  let watchers: vscode.FileSystemWatcher[] = [];
  const refresh = async () => {
    try {
      await client.sendNotification("rils/hostManifestChanged", {
        hostManifestProjects: resolveHostManifestProjects(),
      });
    } catch (error) {
      console.error("Rils manifest refresh failed:", error);
    }
  };
  const watch = (pattern: vscode.RelativePattern) => {
    const watcher = vscode.workspace.createFileSystemWatcher(pattern);
    watcher.onDidCreate(refresh);
    watcher.onDidChange(refresh);
    watcher.onDidDelete(refresh);
    watchers.push(watcher);
  };
  const configure = () => {
    for (const watcher of watchers) watcher.dispose();
    watchers = [];
    for (const folder of vscode.workspace.workspaceFolders ?? []) {
      watch(new vscode.RelativePattern(folder, "**/*.rilshm"));
      watch(new vscode.RelativePattern(folder, "**/rils.toml"));
    }
    // Explicit overrides can live outside all workspace folders.
    const external = new Set(resolveHostManifestProjects().flatMap(project => project.hostManifestPaths));
    for (const file of external) {
      watch(new vscode.RelativePattern(vscode.Uri.file(path.dirname(file)), path.basename(file)));
    }
  };
  configure();
  context.subscriptions.push(
    { dispose: () => watchers.forEach(watcher => watcher.dispose()) },
    vscode.workspace.onDidChangeConfiguration(event => {
      if (event.affectsConfiguration("rils.hostManifest.path")) {
        configure();
        void refresh();
      }
    }),
  );
}
