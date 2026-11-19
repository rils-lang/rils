import * as path from "node:path";

export interface HostManifestProject {
  projectUri: string;
  hostManifestPaths: string[];
}

export function hostManifestProjects(
  folders: ReadonlyArray<{ uri: string; fsPath: string; configured: string }>,
): HostManifestProject[] {
  return folders.flatMap(({ uri, fsPath, configured }) => {
    const selection = configured.trim();
    // An absent override leaves discovery to this project's rils.toml/defaults.
    return selection ? [{
      projectUri: uri,
      hostManifestPaths: [path.resolve(fsPath, selection)],
    }] : [];
  });
}
