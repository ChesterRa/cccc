import type { WorkspaceGitStatus } from "../../types";

const GIT_BADGE: Record<WorkspaceGitStatus, string> = {
  modified: "M",
  added: "A",
  deleted: "D",
  renamed: "R",
  untracked: "U",
  conflicted: "!",
};

/** One git status mark, shared by the files tree and the changes panel so the same state
 * reads the same way in both. Colour comes from lcd.css on data-git-status; conflicted is
 * the only state with its own colour. */
export function WorkspaceGitBadge({ status }: { status: WorkspaceGitStatus }) {
  return (
    <span
      aria-label={status}
      data-git-status={status}
      className="ml-1 w-3 shrink-0 text-center text-[11px] font-semibold tabular-nums"
    >
      {GIT_BADGE[status]}
    </span>
  );
}
