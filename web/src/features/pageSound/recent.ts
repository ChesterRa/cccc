// The last messages this browser played a sound for, so the same message does not sound twice:
// when another page takes over the sounds just as it arrives, or when the server sends it twice
// while discovering a new Group. Only the page that plays the sounds writes it.
const KEY = "cccc-page-sound-recent";
const LIMIT = 50;

function read(): string[] {
  try {
    const parsed: unknown = JSON.parse(window.localStorage.getItem(KEY) || "[]");
    return Array.isArray(parsed)
      ? parsed.filter((item): item is string => typeof item === "string")
      : [];
  } catch {
    return [];
  }
}

/** A copied Group repeats its source's event IDs, so the key carries the Group too. */
export function pageSoundEventKey(groupId: string, eventId: string): string {
  return groupId && eventId ? `${groupId}:${eventId}` : "";
}

export function pageSoundPlayed(key: string): boolean {
  return read().includes(key);
}

export function rememberPageSoundPlayed(key: string): void {
  const keys = read().filter((item) => item !== key);
  keys.push(key);
  try {
    window.localStorage.setItem(KEY, JSON.stringify(keys.slice(-LIMIT)));
  } catch {
    // Without storage the same message can sound twice on a takeover; nothing else depends on it.
  }
}
