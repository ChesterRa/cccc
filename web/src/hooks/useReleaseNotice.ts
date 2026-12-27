import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { create } from "zustand";
import {
  dismissReleaseNotice,
  fetchUpdateStatus,
  onAutomaticUpdateChange,
  type AutomaticUpdateStatus,
  type ReleaseNotice,
} from "../services/api/update";

const STATUS_POLL_MS = 5 * 60 * 1000;
/** Past the host's own first check, for a page opened as CCCC started. */
const FIRST_RESULT_MS = 55 * 1000;

/** The newer release this viewer may update to, "" while there is none, and whether the notice at
 *  the top is on screen. */
export const useAvailableRelease = create<{ version: string; noticeShown: boolean }>(() => ({
  version: "",
  noticeShown: false,
}));

/** Reads the host's shared result. Only the host checks the release index. */
export function useReleaseNotice(
  enabled: boolean,
  sseStatus: string | undefined,
  showError: (message: string) => void,
) {
  const { t } = useTranslation("settings");
  const [notice, setNotice] = useState<ReleaseNotice | null>(null);
  const readNow = useRef<() => void>(() => {});

  useEffect(() => {
    const show = (status: AutomaticUpdateStatus | null | undefined) => {
      setNotice(status?.notice ?? null);
      useAvailableRelease.setState({ version: status?.available?.version ?? "" });
    };
    if (!enabled) {
      show(null);
      return;
    }
    let stopped = false;
    let request = 0;
    const read = async () => {
      if (document.visibilityState === "hidden") return;
      const reading = ++request;
      const result = await fetchUpdateStatus();
      if (stopped || reading !== request) return;
      if (result.ok) show(result.result.status?.automatic);
      else if (result.error.code === "auth_required" || result.error.code === "admin_required")
        show(null);
    };
    const readVisible = () => void read();
    const unsubscribe = onAutomaticUpdateChange((status) => {
      request += 1;
      show(status);
    });
    readNow.current = readVisible;
    readVisible();
    window.addEventListener("focus", readVisible);
    document.addEventListener("visibilitychange", readVisible);
    const first = window.setTimeout(readVisible, FIRST_RESULT_MS);
    const timer = window.setInterval(readVisible, STATUS_POLL_MS);
    return () => {
      stopped = true;
      readNow.current = () => {};
      unsubscribe();
      window.removeEventListener("focus", readVisible);
      document.removeEventListener("visibilitychange", readVisible);
      window.clearTimeout(first);
      window.clearInterval(timer);
    };
  }, [enabled]);

  useEffect(() => {
    if (sseStatus === "connected") readNow.current();
  }, [sseStatus]);

  return {
    notice: enabled ? notice : null,
    dismiss: async () => {
      if (!enabled || !notice) return;
      const result = await dismissReleaseNotice(notice.version);
      if (!result.ok) showError(t("update.dismissNoticeFailed"));
    },
  };
}
