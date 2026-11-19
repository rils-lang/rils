import * as vscode from "vscode";
import { hostManifestProjects, HostManifestProject } from "./manifest-config";

export function resolveHostManifestProjects(): HostManifestProject[] {
  return hostManifestProjects((vscode.workspace.workspaceFolders ?? []).map(folder => ({
    uri: folder.uri.toString(),
    fsPath: folder.uri.fsPath,
    configured: vscode.workspace.getConfiguration("rils", folder.uri)
      .get<string>("hostManifest.path", ""),
  })));
}
