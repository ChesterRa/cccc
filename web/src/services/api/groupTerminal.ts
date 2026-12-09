import { apiJson, withAuthToken } from "./base";

/** A Group's own terminal. Its generation changes on every start. */
export type GroupTerminalStatus = {
  group_id: string;
  running: boolean;
  generation: string | null;
  /** Who works in it with the user; read with parseGroupTerminalCollaboration. */
  collaboration?: unknown;
  /** Whether Chet could be invited when this status was read; an invitation checks again. */
  chet_available?: boolean;
};

/** The agent the user works with in the terminal. */
export type GroupTerminalInviteeRequest = { kind: "member"; actor_id: string } | { kind: "chet" };

const terminalPath = (groupId: string) =>
  `/api/v1/groups/${encodeURIComponent(groupId)}/group-terminal`;

export const fetchGroupTerminalStatus = (groupId: string) =>
  apiJson<GroupTerminalStatus>(terminalPath(groupId));

export const startGroupTerminal = (groupId: string, size?: { cols: number; rows: number }) =>
  apiJson<GroupTerminalStatus>(`${terminalPath(groupId)}/start`, {
    method: "POST",
    body: JSON.stringify(size ?? {}),
  });

export const stopGroupTerminal = (groupId: string, generation: string) =>
  apiJson<GroupTerminalStatus>(`${terminalPath(groupId)}/stop`, {
    method: "POST",
    body: JSON.stringify({ generation }),
  });

// Every collaboration change names the terminal it was made for, so a late click never
// reaches a reopened shell. Each answers with the status.
const collaborate = (groupId: string, action: string, body: Record<string, unknown>) =>
  apiJson<GroupTerminalStatus>(`${terminalPath(groupId)}/${action}`, {
    method: "POST",
    body: JSON.stringify(body),
  });

export const inviteToGroupTerminal = (
  groupId: string,
  generation: string,
  invitee: GroupTerminalInviteeRequest,
) => collaborate(groupId, "invite", { generation, invitee });

export const endGroupTerminalCollab = (groupId: string, generation: string) =>
  collaborate(groupId, "end-collab", { generation });

export const pauseGroupTerminalAgent = (groupId: string, generation: string, paused: boolean) =>
  collaborate(groupId, "pause", { generation, paused });

export const decideGroupTerminalLock = (
  groupId: string,
  generation: string,
  requestId: string,
  approve: boolean,
) => collaborate(groupId, "lock", { generation, request_id: requestId, approve });

export const unlockGroupTerminal = (groupId: string, generation: string) =>
  collaborate(groupId, "unlock", { generation });

export const clearGroupTerminalPaste = (groupId: string, generation: string, pasteId: string) =>
  collaborate(groupId, "paste-clear", { generation, paste_id: pasteId });

export function getGroupTerminalWebSocketUrl(groupId: string, generation: string, query: string) {
  const params = new URLSearchParams(query);
  params.set("generation", generation);
  const protocol = window.location.protocol === "https:" ? "wss:" : "ws:";
  return withAuthToken(`${protocol}//${window.location.host}${terminalPath(groupId)}/ws?${params}`);
}
