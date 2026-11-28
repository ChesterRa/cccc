import type { ActorAvatarBadge, ActorAvatarBadgeColor } from "../types";

export const AVATAR_BADGE_COLORS: readonly ActorAvatarBadgeColor[] = [
  "slate",
  "rust",
  "amber",
  "olive",
  "teal",
  "cobalt",
  "plum",
  "rose",
] as const;

const AVATAR_BADGE_COLOR_SET = new Set<string>(AVATAR_BADGE_COLORS);
// Unicode C0/C1 control characters (mirrors Rust char::is_control).
// eslint-disable-next-line no-control-regex
const CONTROL_CHAR_RE = /[\u0000-\u001F\u007F-\u009F]/u;
const WHITESPACE_CHAR_RE = /\s/u;
// East Asian wide / fullwidth ranges for compact 20px tile sizing.
const WIDE_CHAR_RE =
  /[\u1100-\u115F\u2E80-\u9FFF\uAC00-\uD7A3\uF900-\uFAFF\uFE10-\uFE19\uFE30-\uFE6F\uFF00-\uFF60\uFFE0-\uFFE6]/u;

export function isAvatarBadgeColor(value: unknown): value is ActorAvatarBadgeColor {
  return typeof value === "string" && AVATAR_BADGE_COLOR_SET.has(value);
}

/** Validate 1-2 trimmed visible Unicode scalar characters (no whitespace or control chars). */
export function validateAvatarInitials(raw: string): { ok: true; text: string } | { ok: false } {
  const text = String(raw || "").trim();
  const scalars = Array.from(text);
  if (scalars.length < 1 || scalars.length > 2) return { ok: false };
  for (const ch of scalars) {
    if (WHITESPACE_CHAR_RE.test(ch) || CONTROL_CHAR_RE.test(ch)) {
      return { ok: false };
    }
  }
  return { ok: true, text };
}

export function normalizeAvatarBadge(value: unknown): ActorAvatarBadge | null {
  if (!value || typeof value !== "object") return null;
  const candidate = value as { text?: unknown; color?: unknown };
  if (typeof candidate.text !== "string" || !isAvatarBadgeColor(candidate.color)) {
    return null;
  }
  const validated = validateAvatarInitials(candidate.text);
  if (!validated.ok) return null;
  return { text: validated.text, color: candidate.color };
}

export function sameAvatarBadge(a?: ActorAvatarBadge | null, b?: ActorAvatarBadge | null): boolean {
  const left = normalizeAvatarBadge(a);
  const right = normalizeAvatarBadge(b);
  if (!left && !right) return true;
  if (!left || !right) return false;
  return left.text === right.text && left.color === right.color;
}

/** First two visible (non-whitespace, non-control) Unicode scalar chars, preserving casing. */
export function deriveAvatarInitials(title?: string | null, actorId?: string | null): string {
  const takeVisible = (source?: string | null): string => {
    const out: string[] = [];
    for (const ch of Array.from(String(source || ""))) {
      if (WHITESPACE_CHAR_RE.test(ch) || CONTROL_CHAR_RE.test(ch)) continue;
      out.push(ch);
      if (out.length === 2) break;
    }
    return out.join("");
  };
  return takeVisible(title) || takeVisible(actorId);
}

/** Deterministic palette color from actorId via 64-bit FNV-1a (matches Rust cccc-core::avatar::default_color). */
export function defaultAvatarBadgeColor(actorId?: string | null): ActorAvatarBadgeColor {
  const bytes = new TextEncoder().encode(String(actorId || ""));
  let hash = 0xcbf29ce484222325n;
  for (const byte of bytes) {
    hash = ((hash ^ BigInt(byte)) * 0x0100000001b3n) & 0xffffffffffffffffn;
  }
  return AVATAR_BADGE_COLORS[Number(hash % BigInt(AVATAR_BADGE_COLORS.length))];
}

export function isWideTwoCharBadge(text: string): boolean {
  const scalars = Array.from(text);
  return scalars.length >= 2 && scalars.some((ch) => WIDE_CHAR_RE.test(ch));
}
