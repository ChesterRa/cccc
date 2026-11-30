import type { RuntimeMode } from "../types";

const PREVIEW_COPY = {
  qoder: { label: "qoderPreviewLabel", hint: "qoderPreviewHint" },
  vibe: { label: "vibePreviewLabel", hint: "vibePreviewHint" },
} as const;

export function runtimePreviewKeys(runtime: string) {
  return runtime === "qoder" || runtime === "vibe" ? PREVIEW_COPY[runtime] : undefined;
}

export function initialRuntimeMode(runtime: string): RuntimeMode {
  return runtimePreviewKeys(runtime) ? "acp" : "default";
}
