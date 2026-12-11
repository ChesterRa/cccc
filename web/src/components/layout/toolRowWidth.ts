/**
 * The sidebar tool row's one width rule for its two idle entries, Chet and the realtime voice.
 * Below the width at which both names fit in every language, both drop their names and show
 * centred icons; at or above it, both show their names. The row is the container
 * (`@container/tool-row`), so a lone Chet entry elsewhere keeps its name.
 *
 * The narrowest sidebar, 200px, shows the two icons alone at the default text size, and a little
 * wider shows both names. The query reads the row's content box, without its padding (18px at
 * the default text size). Measured in the browser, both names need a row of 171px in Chinese and
 * Japanese and 178px in English at the default text size, and 209px and 217px at the 125% size.
 * 11.5rem hides them below a 202px row at the default size and below a 252.5px row at 125%, over
 * every measured width; at smaller text sizes both names show at the narrowest sidebar.
 * Tailwind reads these class names literally from this file.
 */
export const toolRowNarrow = {
  hide: "@max-[11.5rem]/tool-row:hidden",
  fill: "@max-[11.5rem]/tool-row:flex-1 @max-[11.5rem]/tool-row:justify-center",
  bigIcon: "@max-[11.5rem]/tool-row:[&_svg]:size-6",
} as const;
