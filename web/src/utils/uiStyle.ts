import { useSyncExternalStore } from "react";
import { syncThemeColorMeta } from "./theme";

/**
 * Appearance choices stored per browser. The pixel (LCD) style is the only interface
 * style; a style stored by a build that offered another reads as the pixel style.
 */
export type UiStyle = "lcd";
export type LcdBodyFont = "proportional" | "mono" | "pixel";
export type LcdWidth = "column" | "wide" | "full";
export type LcdMotion = "on" | "off";
/** A whole ground-and-ink set for one theme; light and dark each keep their own. */
export type LcdPalette = "default" | "gray" | "blue";
export type UiStylePrefs = {
  style: UiStyle;
  lcdBody: LcdBodyFont;
  lcdWidth: LcdWidth;
  lcdMotion: LcdMotion;
  lcdPaletteLight: LcdPalette;
  lcdPaletteDark: LcdPalette;
};

// Use a new key so the former preview choice does not override the restored default.
export const UI_STYLE_STORAGE_KEY = "cccc-ui-style-v2";
export const LCD_BODY_STORAGE_KEY = "cccc-ui-lcd-body";
export const LCD_WIDTH_STORAGE_KEY = "cccc-ui-lcd-width";
export const LCD_MOTION_STORAGE_KEY = "cccc-ui-lcd-motion";
// index.html reads these two before the first paint; keep its copy of the rule in step.
export const LCD_PALETTE_LIGHT_STORAGE_KEY = "cccc-ui-lcd-palette-light";
export const LCD_PALETTE_DARK_STORAGE_KEY = "cccc-ui-lcd-palette-dark";

const STORAGE_KEYS: Record<keyof UiStylePrefs, string> = {
  style: UI_STYLE_STORAGE_KEY,
  lcdBody: LCD_BODY_STORAGE_KEY,
  lcdWidth: LCD_WIDTH_STORAGE_KEY,
  lcdMotion: LCD_MOTION_STORAGE_KEY,
  lcdPaletteLight: LCD_PALETTE_LIGHT_STORAGE_KEY,
  lcdPaletteDark: LCD_PALETTE_DARK_STORAGE_KEY,
};

export const DEFAULT_UI_STYLE_PREFS: UiStylePrefs = {
  style: "lcd",
  lcdBody: "proportional",
  lcdWidth: "column",
  lcdMotion: "on",
  lcdPaletteLight: "default",
  lcdPaletteDark: "default",
};

function normalizeLcdPalette(value: unknown): LcdPalette {
  return value === "gray" || value === "blue" ? value : "default";
}

export function normalizeUiStylePrefs(raw: {
  style?: unknown;
  lcdBody?: unknown;
  lcdWidth?: unknown;
  lcdMotion?: unknown;
  lcdPaletteLight?: unknown;
  lcdPaletteDark?: unknown;
}): UiStylePrefs {
  return {
    style: "lcd",
    lcdBody: raw.lcdBody === "pixel" || raw.lcdBody === "mono" ? raw.lcdBody : "proportional",
    lcdWidth: raw.lcdWidth === "wide" || raw.lcdWidth === "full" ? raw.lcdWidth : "column",
    lcdMotion: raw.lcdMotion === "off" ? "off" : "on",
    lcdPaletteLight: normalizeLcdPalette(raw.lcdPaletteLight),
    lcdPaletteDark: normalizeLcdPalette(raw.lcdPaletteDark),
  };
}

function readStorage(key: string): string | null {
  try {
    return window.localStorage.getItem(key);
  } catch {
    return null;
  }
}

function writeStorage(key: string, value: string) {
  try {
    window.localStorage.setItem(key, value);
  } catch {
    // Blocked storage keeps the choice for this page only.
  }
}

export function readStoredUiStylePrefs(): UiStylePrefs {
  if (typeof window === "undefined") return DEFAULT_UI_STYLE_PREFS;
  return normalizeUiStylePrefs({
    style: readStorage(UI_STYLE_STORAGE_KEY),
    lcdBody: readStorage(LCD_BODY_STORAGE_KEY),
    lcdWidth: readStorage(LCD_WIDTH_STORAGE_KEY),
    lcdMotion: readStorage(LCD_MOTION_STORAGE_KEY),
    lcdPaletteLight: readStorage(LCD_PALETTE_LIGHT_STORAGE_KEY),
    lcdPaletteDark: readStorage(LCD_PALETTE_DARK_STORAGE_KEY),
  });
}

function reducedMotionQuery(): MediaQueryList | null {
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") return null;
  return window.matchMedia("(prefers-reduced-motion: reduce)");
}

/**
 * `data-lcd-motion` is the effective setting: off when the user turns motion off or
 * the system asks for reduced motion, so each still form needs one rule.
 */
export function applyUiStylePrefs(prefs: UiStylePrefs) {
  if (typeof document === "undefined") return;
  const root = document.documentElement;
  root.dataset.uiStyle = prefs.style;
  root.dataset.lcdBody = prefs.lcdBody;
  root.dataset.lcdWidth = prefs.lcdWidth;
  root.dataset.lcdMotion =
    prefs.lcdMotion === "off" || reducedMotionQuery()?.matches ? "off" : "on";
  // Both are set; lcd.css applies the one for the theme in use.
  root.dataset.lcdPaletteLight = prefs.lcdPaletteLight;
  root.dataset.lcdPaletteDark = prefs.lcdPaletteDark;
}

let current: UiStylePrefs = readStoredUiStylePrefs();
const listeners = new Set<() => void>();
reducedMotionQuery()?.addEventListener?.("change", () => applyUiStylePrefs(current));

export function getUiStylePrefs(): UiStylePrefs {
  return current;
}

export function setUiStylePrefs(patch: Partial<UiStylePrefs>) {
  const next = normalizeUiStylePrefs({ ...current, ...patch });
  const changed = (Object.keys(STORAGE_KEYS) as (keyof UiStylePrefs)[]).filter(
    (field) => next[field] !== current[field],
  );
  if (!changed.length) return;
  current = next;
  // Write only what changed: another open tab may have stored newer values for the rest.
  for (const field of changed) writeStorage(STORAGE_KEYS[field], next[field]);
  applyUiStylePrefs(next);
  if (changed.some((field) => field === "lcdPaletteLight" || field === "lcdPaletteDark"))
    syncThemeColorMeta();
  listeners.forEach((listener) => listener());
}

export function subscribeUiStylePrefs(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function useUiStylePrefs(): UiStylePrefs {
  return useSyncExternalStore(subscribeUiStylePrefs, getUiStylePrefs, () => DEFAULT_UI_STYLE_PREFS);
}

function subscribeReducedMotion(listener: () => void) {
  const query = reducedMotionQuery();
  query?.addEventListener?.("change", listener);
  return () => query?.removeEventListener?.("change", listener);
}

/** True while the system asks for reduced motion (it stills LCD motion whatever is chosen). */
export function useSystemReducedMotion(): boolean {
  return useSyncExternalStore(
    subscribeReducedMotion,
    () => reducedMotionQuery()?.matches ?? false,
    () => false,
  );
}
