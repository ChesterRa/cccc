import { createContext } from "react";
import type { Summary } from "./usePendingSummary";

export const PendingSummaryContext = createContext<{
  summaries: Record<string, Summary>;
  refresh: () => void;
  /** Add what the person has just had in front of them, then refresh. */
  attended?: Set<string>;
} | null>(null);
