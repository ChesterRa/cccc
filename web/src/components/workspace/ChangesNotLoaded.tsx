import type { WorkspaceFilesController } from "./useWorkspaceFiles";
import { PanelNotLoaded } from "../PartNotLoaded";

/** The change view covers the conversation, so it closes again when it did not load. */
export function ChangesNotLoaded({ files }: { files: WorkspaceFilesController }) {
  return <PanelNotLoaded onClose={files.changes.close} />;
}
