import type { Actor } from "../types";

/**
 * Whether to tell the user that messages and daemon restore will not start this member. The
 * daemon marks such a DeepSeek member; the hint shows only while the member is shown stopped,
 * so it never sits beside a stop control.
 */
export function manualStartHintShown(actor: Actor, isRunning: boolean): boolean {
  return actor.runtime_manual_start_required === true && !isRunning;
}
