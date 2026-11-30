/** A preview step requires a deliberate movement, clearly more across than down. */
export function horizontalSwipeStep(dx: number, dy: number): -1 | 0 | 1 {
  const horizontal = Math.abs(dx);
  if (horizontal < 56 || horizontal < Math.abs(dy) * 1.5) return 0;
  return dx < 0 ? 1 : -1;
}
