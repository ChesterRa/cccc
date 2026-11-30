import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  dismissReleaseNotice,
  fetchUpdateStatus,
  onAutomaticUpdateChange,
  type ReleaseNotice,
} from "../services/api/update";

const STATUS_POLL_MS = 5 * 60 * 1000;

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
    if (!enabled) {
      setNotice(null);
      return;
    }
    let stopped = false;
    let request = 0;
    const read = async () => {
      if (document.visibilityState === "hidden") return;
      const reading = ++request;
      const result = await fetchUpdateStatus();
      if (stopped || reading !== request) return;
      if (result.ok) setNotice(result.result.status?.automatic?.notice ?? null);
      else if (result.error.code === "auth_required" || result.error.code === "admin_required")
        setNotice(null);
    };
    const readVisible = () => void read();
    const unsubscribe = onAutomaticUpdateChange((status) => {
      request += 1;
      setNotice(status.notice);
    });
    readNow.current = readVisible;
    readVisible();
    window.addEventListener("focus", readVisible);
    document.addEventListener("visibilitychange", readVisible);
    const timer = window.setInterval(readVisible, STATUS_POLL_MS);
    return () => {
      stopped = true;
      readNow.current = () => {};
      unsubscribe();
      window.removeEventListener("focus", readVisible);
      document.removeEventListener("visibilitychange", readVisible);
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
