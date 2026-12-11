/** Chet's split between its conversation and the Activity: the stored ratio and its limits. */
export const SPLIT_RATIO_STORAGE_KEY = "cccc.codexVoice.splitRatio.v1";
export const DEFAULT_SPLIT_RATIO = (100 * 1.15) / 2.15;
export const SPLIT_HANDLE_WIDTH = 8;

export function loadSplitRatio(): number {
  try {
    const value = Number(window.localStorage.getItem(SPLIT_RATIO_STORAGE_KEY));
    if (Number.isFinite(value) && value > 0 && value < 100) return value;
  } catch {
    // Layout preferences are optional when browser storage is unavailable.
  }
  return DEFAULT_SPLIT_RATIO;
}

/** The ratios a split `available` pixels wide allows: 300px for the conversation, 360 beside it. */
export function splitRatioBounds(available: number) {
  return {
    minimum: Math.min(50, (300 / available) * 100),
    maximum: Math.max(50, 100 - (360 / available) * 100),
  };
}

/**
 * The conversation pane's width in a split `width` pixels wide, at the reader's stored ratio:
 * the width Chet keeps while the pane beside it is hidden, so showing it moves no line.
 */
export function splitConversationWidth(width: number): number {
  const available = Math.max(1, width - SPLIT_HANDLE_WIDTH);
  const { minimum, maximum } = splitRatioBounds(available);
  return (available * Math.min(maximum, Math.max(minimum, loadSplitRatio()))) / 100;
}
