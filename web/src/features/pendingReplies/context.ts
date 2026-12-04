import { createContext } from "react";
import type { Summary } from "./usePendingSummary";

export const PendingSummaryContext = createContext<{
  summaries: Record<string, Summary>;
  refresh: () => void;
} | null>(null);
