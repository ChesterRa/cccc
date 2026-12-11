/**
 * The sidebar tool row's one width rule for its two idle entries, Chet and the realtime voice.
 * Below the width at which both names fit in every language, both drop their names and show
 * centred icons; at or above it, both show their names. The row is the container
 * (`@container/tool-row`), so a lone Chet entry elsewhere keeps its name.
 *
 * The query reads the row's content box, without its 18px of padding. Measured in the browser,
 * both names need a row of 195px in Chinese, 229px in English and 243px in Japanese (Latin text
 * uses the bundled IBM Plex Sans; CJK glyphs are full width). 14.25rem hides them up to a 246px
 * row, over the Japanese width, and still shows both at the default 248px sidebar.
 * Tailwind reads these class names literally from this file.
 */
export const toolRowNarrow = {
  hide: "@max-[14.25rem]/tool-row:hidden",
  fill: "@max-[14.25rem]/tool-row:flex-1 @max-[14.25rem]/tool-row:justify-center",
  bigIcon: "@max-[14.25rem]/tool-row:[&_svg]:size-6",
} as const;
