import { apiJson, withAuthToken } from "./base";

/** A Group's own terminal. Its generation changes on every start. */
export type GroupTerminalStatus = { group_id: string; running: boolean; generation: string | null };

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

export function getGroupTerminalWebSocketUrl(groupId: string, generation: string, query: string) {
  const params = new URLSearchParams(query);
  params.set("generation", generation);
  const protocol = window.location.protocol === "https:" ? "wss:" : "ws:";
  return withAuthToken(`${protocol}//${window.location.host}${terminalPath(groupId)}/ws?${params}`);
}
