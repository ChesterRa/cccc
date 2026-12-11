/**
 * The sidebar tool row's one width rule for its two idle entries, Chet and the realtime voice.
 * Idle, the row is two equal halves around the divider, each entry centred in its own. Both show
 * their names wherever both fit; below that width both drop their names and show their icons.
 * The row is the container (`@container/tool-row`), so a lone Chet entry elsewhere keeps its name.
 *
 * The query reads the row's content box, without its padding (18px at the default text size).
 * Measured in the browser, both names need a box of 9.81rem in Chinese, English and Japanese, at
 * the default size and at 125% alike; Chet's half sets it. 10.25rem leaves 7px to spare at the
 * default size, where even the narrowest sidebar (a 182px box) shows both names, and at 125% the
 * names show from a sidebar of about 228px.
 * Tailwind reads these class names literally from this file.
 */
export const toolRowNarrow = {
  hide: "@max-[10.25rem]/tool-row:hidden",
  bigIcon: "@max-[10.25rem]/tool-row:[&_svg]:size-6",
} as const;
