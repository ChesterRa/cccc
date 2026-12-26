import { useEffect, useState } from "react";
import { ccccAnswers } from "../services/api";

const FIRST_CHECK_MS = 5_000;
const CHECK_AGAIN_MS = 3_000;
const STILL_ANSWERING_MS = 15_000;

/**
 * Whether CCCC itself stopped answering. An interrupted event stream does not say so: a hidden
 * tab closes its own, and a proxy can drop one while requests still work. So this asks, and
 * takes two failures in a row while the page stays in view.
 */
export function useCcccUnreachable(interrupted: boolean): boolean {
  const [unreachable, setUnreachable] = useState(false);
  useEffect(() => {
    if (!interrupted) return;
    let timer = 0;
    let failures = 0;
    let round = 0;
    const check = async () => {
      const current = ++round;
      const answered = await ccccAnswers(CHECK_AGAIN_MS);
      if (current !== round) return;
      failures = answered ? 0 : failures + 1;
      if (answered) setUnreachable(false);
      else if (failures > 1) setUnreachable(true);
      timer = window.setTimeout(check, answered ? STILL_ANSWERING_MS : CHECK_AGAIN_MS);
    };
    // A computer waking up fails its first requests, so a return to the page starts over.
    const watch = () => {
      window.clearTimeout(timer);
      round += 1;
      failures = 0;
      if (!document.hidden) timer = window.setTimeout(check, FIRST_CHECK_MS);
    };
    watch();
    document.addEventListener("visibilitychange", watch);
    return () => {
      round += 1;
      window.clearTimeout(timer);
      document.removeEventListener("visibilitychange", watch);
      setUnreachable(false);
    };
  }, [interrupted]);
  return interrupted && unreachable;
}
