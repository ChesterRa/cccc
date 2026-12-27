import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  reloadForFailedPart,
  reloadPageOnRequest,
  type FailedPart,
} from "../features/connect/reloadPage";
import { useUIStore } from "../stores/useUIStore";
import { LazyModalFallback } from "./LazyModalFallback";
import { buttonVariants } from "./ui/button-variants";

const ASK_AGAIN_MS = 3_000;

/**
 * Stands in, where it would have been, for a part of the page that did not load, and brings it in
 * once CCCC answers. While a reload would discard something, it is left to the user.
 */
export function PartNotLoaded() {
  const { t } = useTranslation(["layout", "common"]);
  const rootRef = useRef<HTMLDivElement>(null);
  const [state, setState] = useState<FailedPart | "asking">("asking");
  useEffect(() => {
    let left = false;
    let timer = 0;
    const ask = async () => {
      // While the user is elsewhere in the page, no further check starts.
      const shown = !!rootRef.current?.getClientRects().length;
      const result = shown ? await reloadForFailedPart() : "unreachable";
      if (left) return;
      if (shown) setState(result);
      if (result === "unreachable") timer = window.setTimeout(ask, ASK_AGAIN_MS);
    };
    void ask();
    return () => {
      left = true;
      window.clearTimeout(timer);
    };
  }, []);

  return (
    <div
      ref={rootRef}
      className="flex h-full flex-1 flex-col items-center justify-center gap-4 p-6 text-center text-sm text-[var(--color-text-secondary)]"
    >
      <p role="status" className="max-w-[400px]">
        {state === "unreachable"
          ? t("partUnreachable")
          : state === "held"
            ? t("partNeedsRefresh")
            : t("common:loading")}
      </p>
      {state === "held" ? (
        <button
          type="button"
          onClick={() => reloadPageOnRequest(t("webUpdateReloadConfirm"))}
          className={buttonVariants({ variant: "outline" })}
          data-lcd-key
        >
          {t("refreshPage")}
        </button>
      ) : null}
    </div>
  );
}

function ClosesAndSaysWhy({ onClose }: { onClose?: () => void }) {
  const { t } = useTranslation("layout");
  useEffect(() => {
    let left = false;
    void reloadForFailedPart().then((result) => {
      if (left || result === "reloading") return;
      onClose?.();
      const ui = useUIStore.getState();
      if (result === "unreachable") ui.showError(t("partUnreachable"));
      else {
        ui.showNotice({
          message: t("partNeedsRefresh"),
          actionLabel: t("refreshPage"),
          onAction: () => reloadPageOnRequest(t("webUpdateReloadConfirm")),
        });
      }
    });
    return () => {
      left = true;
    };
  }, [onClose, t]);
  return null;
}

/**
 * For a panel that did not load: closes it again and says why. What it covered stays in reach, such
 * as a card with an answer picked but not sent.
 */
export function PanelNotLoaded({
  isOpen = true,
  onClose,
}: {
  isOpen?: boolean;
  onClose?: () => void;
}) {
  return isOpen ? <ClosesAndSaysWhy onClose={onClose} /> : null;
}

/** The same for a window over the page, which goes on saying that it loads until then. */
export function WindowNotLoaded({
  isOpen = true,
  onClose,
}: {
  isOpen?: boolean;
  onClose?: () => void;
}) {
  return isOpen ? (
    <>
      <LazyModalFallback />
      <ClosesAndSaysWhy onClose={onClose} />
    </>
  ) : null;
}
