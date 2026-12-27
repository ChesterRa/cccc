import { useEffect, useRef, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { ActorAvatar } from "../../components/ActorAvatar";
import { LcdSpinner } from "../../components/LcdSpinner";
import { showStartError } from "../../hooks/runtimeSessionReplacedNotice";
import { useGroupActions } from "../../hooks/useGroupActions";
import { addActor, startActor } from "../../services/api";
import { useGroupStore, useUIStore } from "../../stores";
import { isWebModelRuntime, RUNTIME_INFO, SUPPORTED_RUNTIMES } from "../../types";
import { formatDaemonError } from "../../utils/daemonErrorText";
import { runtimeDetectionKey } from "../../utils/runtimeDetection";
import { commandChangesWithMode, initialRuntimeMode } from "../../utils/runtimeModes";

const SHOWN = 6;
/** Written out whole, so that the check of our links into the docs finds them. */
const GUIDE = "https://chesterra.github.io/cccc/guide/getting-started/#what-you-need";
const GUIDE_ZH = "https://chesterra.github.io/cccc/guide/getting-started/index-zh#what-you-need";

/**
 * One key per agent CLI found on this computer: a press adds one member and starts it. The same
 * CLI may be pressed again for a second member. Nothing is chosen for the user, and everything
 * else (a saved profile, a Web Model, a command, a session) stays in the Add Agent form. An empty
 * Group for which no CLI was found says what is missing and where to get it. If another look finds
 * none either, it says how to make CCCC see a folder that was not on its PATH when it started.
 */
export function QuickAddAgents({
  groupId,
  isDark,
  hint,
  onMore,
  children,
}: {
  groupId: string;
  isDark: boolean;
  hint: string;
  onMore: () => void;
  /** Shown instead when looking failed, or when a Group with members has no CLI to offer. */
  children?: ReactNode;
}) {
  const { t, i18n } = useTranslation("chat");
  const runtimes = useGroupStore((state) => state.runtimes);
  const status = useGroupStore((state) => state.runtimeDetectionStatus);
  const refreshRuntimes = useGroupStore((state) => state.refreshRuntimes);
  const empty = useGroupStore((state) => state.actors.length === 0);
  const { handleGroupControl } = useGroupActions();
  const [adding, setAdding] = useState("");
  const [all, setAll] = useState(false);
  const [checking, setChecking] = useState(false);
  const [checkedAgain, setCheckedAgain] = useState(false);
  const pending = useRef(false);
  // A new Group looks again, so a CLI installed since then is offered. The next member's keys
  // reuse that answer.
  useEffect(() => {
    const { actors, runtimeDetectionStatus } = useGroupStore.getState();
    if (actors.length === 0 || runtimeDetectionStatus !== "ready") void refreshRuntimes();
  }, [refreshRuntimes]);

  const add = async (runtime: string) => {
    if (pending.current) return;
    pending.current = true;
    setAdding(runtime);
    const { showError } = useUIStore.getState();
    try {
      const before = useGroupStore.getState().actors;
      let n = 1;
      while (before.some((actor) => actor.id === `${runtime}-${n}`)) n += 1;
      const id = `${runtime}-${n}`;
      const first = before.length === 0;
      const added = await addActor(
        groupId,
        id,
        first ? "foreman" : "peer",
        runtime,
        "",
        undefined,
        commandChangesWithMode(runtime) ? { runtimeMode: initialRuntimeMode(runtime) } : undefined,
      );
      await useGroupStore.getState().refreshActors(groupId);
      // Start only what was confirmed. A member of this name in the list may be another
      // window's; after a lost reply the list shows who is in, and the user starts them.
      if (!added.ok) {
        showError(formatDaemonError(added.error));
        return;
      }
      if (first) {
        // By its ID: the user may have opened another Group since the press.
        await handleGroupControl(groupId, "launch");
        return;
      }
      // Only the new member: others may have been stopped on purpose.
      const started = await startActor(groupId, id);
      if (!started.ok) showStartError(groupId, id, started.error);
      await useGroupStore.getState().refreshActors(groupId);
    } finally {
      pending.current = false;
      setAdding("");
    }
  };

  const checkAgain = async () => {
    setChecking(true);
    await refreshRuntimes();
    setChecking(false);
    setCheckedAgain(true);
  };

  if (!checking && (status === "idle" || status === "loading")) return null;
  const found =
    status === "ready"
      ? SUPPORTED_RUNTIMES.filter((name) => {
          if (name === "custom" || isWebModelRuntime(name)) return false;
          const info = runtimes.find((item) => item.name === name);
          // DeepSeek counts as available wherever setup could install it; a path says it did.
          if (name === "deepseek" && !info?.path) return false;
          return runtimeDetectionKey(name, info, status, initialRuntimeMode(name)) === "detected";
        })
      : [];
  const missing = found.length === 0;
  if (missing && (!empty || status === "error")) return children;
  const shown = all ? found : found.slice(0, SHOWN);
  const key =
    "inline-flex min-h-[44px] items-center gap-2 rounded-xl border border-[var(--glass-border-subtle)] px-3 text-sm pointer-fine:min-h-9";
  return (
    <div data-quick-add>
      <p className="mb-3 text-[11px] text-[var(--color-text-tertiary)]" data-status-tone="muted">
        {missing ? t(checkedAgain ? "quickAddStillNone" : "quickAddNone") : hint}
      </p>
      <div className="flex flex-wrap gap-2">
        {missing && (
          <>
            <a
              className={key}
              data-lcd-key
              href={i18n.language.startsWith("zh") ? GUIDE_ZH : GUIDE}
              target="_blank"
              rel="noreferrer"
            >
              {t("quickAddHow")}
            </a>
            <button
              type="button"
              className={key}
              data-lcd-key
              disabled={checking}
              onClick={() => void checkAgain()}
            >
              {checking && <LcdSpinner className="size-5" />}
              {t("actors:runtimeDetection.recheck")}
            </button>
          </>
        )}
        {shown.map((name) => {
          const label = RUNTIME_INFO[name]?.label || name;
          return (
            <button
              key={name}
              type="button"
              className={key}
              data-lcd-key
              aria-label={t("quickAddOne", { label })}
              title={t("quickAddOne", { label })}
              disabled={!!adding}
              onClick={() => void add(name)}
            >
              {adding === name ? (
                <LcdSpinner className="size-5" />
              ) : (
                <ActorAvatar runtime={name} isDark={isDark} sizeClassName="size-5" />
              )}
              {label}
            </button>
          );
        })}
        {shown.length < found.length && (
          <button type="button" className={key} data-lcd-key onClick={() => setAll(true)}>
            {t("quickAddRest", { count: found.length - shown.length })}
          </button>
        )}
        <button type="button" className={key} data-lcd-key onClick={onMore}>
          {t("quickAddMore")}
        </button>
      </div>
    </div>
  );
}
