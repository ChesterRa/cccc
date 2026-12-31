import { useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type {
  Actor,
  ChatMessageData,
  GroupMeta,
  LedgerEvent,
  MessageAttachment,
} from "../../types";
import { classNames } from "../../utils/classNames";
import { forwardedMessageText } from "../../utils/messagePerspective";
import { MOBILE_VIEWPORT_MEDIA_QUERY } from "../../utils/responsiveLayout";
import * as api from "../../services/api";
import { useModalA11y } from "../../hooks/useModalA11y";
import { useScrimEntry } from "../ui/useScrimEntry";
import { useChatObscuringViewOnPhone } from "../../hooks/useChatObscuringView";
import { Button } from "../ui/button";
import { Surface } from "../ui/surface";
import { Textarea } from "../ui/textarea";
import { GroupCombobox } from "../GroupCombobox";
import { useMessageRowNames } from "../messageRow/messageRowParts";
import { getRecipientDisplayName, useActorDisplayNameMap } from "../../hooks/useActorDisplayName";

const GROUP_RECIPIENTS = ["@all", "@foreman", "@peers"];

export interface RelayMessageModalProps {
  isOpen: boolean;
  busy: boolean;
  srcGroupId: string;
  srcEvent: LedgerEvent | null;
  /** The source Group's members, to name its sender; never the destination's. */
  srcActors: Actor[];
  groups: GroupMeta[];
  onCancel: () => void;
  onSubmit: (
    dstGroupId: string,
    to: string[],
    note: string,
    attachments: MessageAttachment[],
  ) => void;
}

export function RelayMessageModal({
  isOpen,
  busy,
  srcGroupId,
  srcEvent,
  srcActors,
  groups,
  onCancel,
  onSubmit,
}: RelayMessageModalProps) {
  const { t } = useTranslation("modals");
  useChatObscuringViewOnPhone(isOpen);
  const dstGroups = useMemo(() => {
    return (groups || [])
      .map((g) => {
        const groupId = String(g.group_id || "").trim();
        const title = String(g.title || "").trim();
        const topic = String(g.topic || "").trim();
        const label = title || topic || groupId;
        return {
          value: groupId,
          label: groupId === srcGroupId ? t("relay.thisGroup", { label }) : label,
          description: label !== groupId ? groupId : undefined,
          keywords: [groupId, title, topic].filter(Boolean),
        };
      })
      .filter((g) => g.value);
  }, [groups, srcGroupId, t]);

  const defaultDstGroupId = useMemo(() => {
    return (dstGroups.find((g) => g.value === srcGroupId) ?? dstGroups[0])?.value || "";
  }, [dstGroups, srcGroupId]);

  const [dstGroupId, setDstGroupId] = useState(() => defaultDstGroupId);
  const [dstActors, setDstActors] = useState<Actor[]>([]);
  const [dstActorsLoadingFor, setDstActorsLoadingFor] = useState(() => defaultDstGroupId);
  const [note, setNote] = useState("");
  // A forward hands someone else's words to a new reader, so its audience is always chosen.
  const [toTokens, setToTokens] = useState<string[]>([]);
  // By position: two files with the same content share one stored path.
  const [chosenFiles, setChosenFiles] = useState<number[]>([]);
  const actorsRequestEpochRef = useRef(0);

  const srcEventId = srcEvent?.id ? String(srcEvent.id) : "";
  const srcBy = srcEvent?.by ? String(srcEvent.by) : "";
  // The source reads as the chat names it: the Group's title and the sender as the message
  // head shows them. The IDs stay in the hover tip for locating the message.
  const groupLabelById = useMemo(() => {
    const out: Record<string, string> = {};
    for (const g of groups || []) {
      const gid = String(g.group_id || "").trim();
      if (gid) out[gid] = String(g.title || "").trim() || gid;
    }
    return out;
  }, [groups]);
  const { senderOf } = useMessageRowNames(srcGroupId, srcActors, groupLabelById);
  const srcGroupLabel = groupLabelById[srcGroupId] || srcGroupId;
  const srcSenderLabel = srcEvent ? senderOf(srcEvent) : "";
  const srcIds = [srcGroupId, srcEventId, srcBy].filter(Boolean).join(" · ");
  // The preview is what is sent; only the note, written below, goes above it.
  const srcPreview = forwardedMessageText("", srcEvent);
  const srcFiles = useMemo(() => {
    const files = (srcEvent?.data as ChatMessageData | undefined)?.attachments;
    return (Array.isArray(files) ? files : []).filter((file) =>
      String(file?.path || "").startsWith("state/blobs/"),
    );
  }, [srcEvent]);
  // A stored file's path resolves only in its own Group.
  const sendsFiles = dstGroupId === srcGroupId;
  const files = sendsFiles ? srcFiles.filter((_, index) => chosenFiles.includes(index)) : [];
  const srcQuoteText = useMemo(() => {
    const d = srcEvent?.data as ChatMessageData | undefined;
    const t = d?.quote_text;
    return typeof t === "string" ? t : "";
  }, [srcEvent]);

  useEffect(() => {
    if (!isOpen) return;
    const gid = String(dstGroupId || "").trim();
    if (!gid) return;
    const epoch = actorsRequestEpochRef.current + 1;
    actorsRequestEpochRef.current = epoch;
    let cancelled = false;
    void api
      .fetchActors(gid, false)
      .then((resp) => {
        if (cancelled || actorsRequestEpochRef.current !== epoch) return;
        if (!resp.ok) {
          setDstActors([]);
          return;
        }
        setDstActors(resp.result.actors || []);
      })
      .finally(() => {
        if (cancelled || actorsRequestEpochRef.current !== epoch) return;
        setDstActorsLoadingFor("");
      });
    return () => {
      cancelled = true;
    };
  }, [dstGroupId, isOpen]);

  const dstActorsBusy = !!dstGroupId && dstActorsLoadingFor === dstGroupId;

  const availableTokens = useMemo(() => {
    const actorIds = (dstActors || []).map((a) => String(a.id || "")).filter((id) => id);
    actorIds.sort();
    return [...GROUP_RECIPIENTS, ...actorIds];
  }, [dstActors]);

  // Members read as the composer names them; the ID stays in the hover text and is what is sent.
  const tokenLabels = useActorDisplayNameMap(dstActors);
  const tokenLabel = (token: string) => getRecipientDisplayName(token, tokenLabels);

  const toggleToken = (token: string) => {
    const t = token.trim();
    if (!t) return;
    setToTokens((prev) => {
      const exists = prev.includes(t);
      if (exists) return prev.filter((x) => x !== t);
      return prev.concat([t]);
    });
  };

  const { modalRef } = useModalA11y(isOpen, onCancel);
  const scrimRef = useScrimEntry<HTMLDivElement>(isOpen);

  useEffect(() => {
    if (!isOpen || !window.matchMedia(MOBILE_VIEWPORT_MEDIA_QUERY).matches) return;
    // The modal's initial focus can leave the audience to choose below the fixed footer. Reveal
    // it only when the focused control and the recipients can both stay in view; very short
    // screens keep the focused control visible and let the user scroll the form normally.
    const frame = requestAnimationFrame(() => {
      const modal = modalRef.current;
      const scroll = modal?.querySelector<HTMLElement>("[data-relay-scroll]");
      const recipient = modal?.querySelector<HTMLButtonElement>(
        "[data-relay-recipient-row] button",
      );
      const focused = document.activeElement;
      if (!scroll || !recipient || !focused || !scroll.contains(focused)) return;
      const viewport = scroll.getBoundingClientRect();
      // The opening animation scales visual rectangles, while scrollTop stays in CSS pixels.
      const scale = viewport.height / scroll.clientHeight;
      if (!Number.isFinite(scale) || scale <= 0) return;
      const missing = (recipient.getBoundingClientRect().bottom - viewport.bottom) / scale;
      const room = (focused.getBoundingClientRect().top - viewport.top) / scale;
      const distance = Math.ceil(missing) + 1;
      if (missing > 0.5 && distance <= room) scroll.scrollTop += distance;
    });
    return () => cancelAnimationFrame(frame);
  }, [isOpen, modalRef]);

  if (!isOpen) return null;

  const canSubmit =
    !!dstGroupId &&
    !!srcEventId &&
    toTokens.length > 0 &&
    (!!(srcPreview || note).trim() || files.length > 0) &&
    !busy;

  return (
    <div
      className="fixed inset-0 flex items-stretch sm:items-start justify-center p-0 sm:p-6 z-50"
      role="dialog"
      aria-modal="true"
      aria-labelledby="relay-modal-title"
    >
      <div
        ref={scrimRef}
        className="absolute inset-0 glass-overlay backdrop-blur-sm"
        onPointerDown={onCancel}
        aria-hidden="true"
      />
      <div
        ref={modalRef}
        className="relative w-full h-full min-h-0 sm:h-auto sm:max-h-[calc(100dvh-7rem)] sm:max-w-2xl sm:mt-14 shadow-2xl overflow-hidden flex flex-col rounded-none sm:rounded-2xl glass-modal"
      >
        <div className="px-6 py-4 border-b safe-area-inset-top border-[var(--glass-border-subtle)]">
          <div
            id="relay-modal-title"
            className="text-lg font-semibold text-[var(--color-text-primary)]"
          >
            {t("relay.title")}
          </div>
          <div className="text-xs mt-1 text-[var(--color-text-muted)]">{t("relay.subtitle")}</div>
        </div>

        <div className="p-6 flex flex-1 min-h-0 flex-col gap-5">
          <div data-relay-scroll className="min-h-0 flex-1 overflow-y-auto">
            <div className="space-y-5">
              {/* Keep the source preview and form reachable when the viewport is short. */}
              <Surface className="overflow-hidden" padding="md" radius="md">
                <div className="text-xs font-semibold text-[var(--color-text-primary)]">
                  {t("relay.source")}
                </div>
                <div
                  className="text-[11px] mt-1 break-words text-[var(--color-text-muted)]"
                  data-relay-source
                  title={srcIds || undefined}
                >
                  {srcGroupLabel} · {srcSenderLabel || "—"}
                </div>
                <div className="mt-2 max-h-[min(40vh,20rem)] overflow-x-hidden overflow-y-auto whitespace-pre-wrap break-words pr-1 text-sm text-[var(--color-text-primary)]">
                  {srcQuoteText ? (
                    <div className="mb-3 border-l-2 border-[var(--glass-border-subtle)] pl-3 text-[var(--color-text-secondary)]">
                      "{srcQuoteText}"
                    </div>
                  ) : null}
                  {srcPreview || (srcFiles.length ? null : t("relay.emptyMessage"))}
                </div>
                {srcFiles.length ? (
                  <div
                    data-relay-files
                    className="mt-3 flex flex-wrap items-center gap-x-4 gap-y-1 border-t border-[var(--glass-border-subtle)] pt-3 text-sm text-[var(--color-text-primary)]"
                  >
                    {sendsFiles ? (
                      <>
                        <span className="basis-full text-[var(--color-text-secondary)] sm:basis-auto">
                          {t("relay.sendFiles")}
                        </span>
                        {srcFiles.map((file, index) => (
                          <label
                            key={index}
                            className="inline-flex min-h-[44px] min-w-0 max-w-full cursor-pointer items-center gap-2 pointer-fine:min-h-7"
                          >
                            <input
                              type="checkbox"
                              className="size-4 shrink-0 cursor-pointer accent-[var(--color-text-primary)]"
                              checked={chosenFiles.includes(index)}
                              onChange={() =>
                                setChosenFiles((prev) =>
                                  prev.includes(index)
                                    ? prev.filter((chosen) => chosen !== index)
                                    : [...prev, index],
                                )
                              }
                              disabled={busy}
                            />
                            <span className="min-w-0 break-all">
                              {file.title?.trim() || String(file.path).split("/").pop()}
                            </span>
                          </label>
                        ))}
                      </>
                    ) : (
                      <span className="text-[var(--color-text-secondary)]">
                        {t("relay.filesStay")}
                      </span>
                    )}
                  </div>
                ) : null}
              </Surface>

              <div className="space-y-5 pr-1">
                {/* Destination group */}
                <div>
                  <label className="block text-xs font-medium mb-2 text-[var(--color-text-secondary)]">
                    {t("relay.destinationGroup")}
                  </label>
                  <GroupCombobox
                    items={dstGroups}
                    value={dstGroupId}
                    onChange={(gid) => {
                      if (gid === dstGroupId) return;
                      // The same ID in another Group is someone else.
                      setToTokens([]);
                      setDstGroupId(gid);
                      setDstActors([]);
                      setDstActorsLoadingFor(gid);
                    }}
                    placeholder={t("relay.destinationGroup")}
                    searchPlaceholder={t("relay.searchDestinationGroup")}
                    emptyText={t("relay.noMatchingGroups")}
                    ariaLabel={t("relay.destinationGroup")}
                    triggerClassName="glass-input min-h-[44px] pointer-fine:min-h-9 w-full px-3 py-2.5 pointer-fine:py-1.5 text-sm"
                    contentClassName="w-[var(--radix-popover-trigger-width)]"
                    disabled={busy || dstGroups.length === 0}
                  />
                </div>

                {/* Recipients */}
                <div>
                  <div className="flex items-center justify-between gap-3">
                    <label className="block text-xs font-medium text-[var(--color-text-secondary)]">
                      {t("relay.recipients")}
                    </label>
                    <Button
                      type="button"
                      variant="ghost"
                      size="sm"
                      data-lcd-key
                      onClick={() => setToTokens([])}
                      disabled={busy || !toTokens.length}
                    >
                      {t("common:reset")}
                    </Button>
                  </div>

                  <div
                    data-relay-recipient-row
                    className={classNames(
                      "mt-2 flex flex-wrap gap-2",
                      dstActorsBusy ? "opacity-60" : "",
                    )}
                  >
                    {availableTokens.map((tok) => {
                      const active = toTokens.includes(tok);
                      return (
                        <button
                          key={tok}
                          type="button"
                          aria-pressed={active}
                          data-lcd-key
                          className={classNames(
                            "min-w-0 max-w-full break-all text-xs px-2.5 py-1.5 rounded-full border transition-colors",
                            active
                              ? "bg-[var(--glass-accent-bg)] border-[var(--glass-accent-border)] text-[var(--color-accent-primary)]"
                              : "bg-[var(--glass-tab-bg)] border-[var(--glass-border-subtle)] text-[var(--color-text-secondary)] hover:bg-[var(--glass-tab-bg-hover)]",
                          )}
                          onClick={() => toggleToken(tok)}
                          disabled={busy}
                          title={tok}
                        >
                          {tokenLabel(tok)}
                        </button>
                      );
                    })}
                  </div>
                  <div className="mt-2 break-words text-xs text-[var(--color-text-muted)]">
                    {toTokens.length
                      ? t("relay.selectedTokens", { tokens: toTokens.map(tokenLabel).join(", ") })
                      : t("relay.chooseRecipients")}
                  </div>
                </div>

                {/* Optional note */}
                <div>
                  <label className="block text-xs font-medium mb-2 text-[var(--color-text-secondary)]">
                    {t("relay.noteLabel")}
                  </label>
                  <Textarea
                    value={note}
                    onChange={(e) => setNote(e.target.value)}
                    rows={3}
                    className="px-3 py-2.5"
                    placeholder={t("relay.notePlaceholder")}
                    disabled={busy}
                  />
                </div>
              </div>
            </div>
          </div>

          <div className="shrink-0 flex gap-3 pt-1 flex-wrap justify-end">
            <Button variant="secondary" onClick={onCancel} disabled={busy}>
              {t("common:cancel")}
            </Button>
            <Button
              onClick={() => onSubmit(dstGroupId, toTokens, note, files)}
              disabled={!canSubmit}
            >
              {busy ? t("relay.sending") : t("relay.relay")}
            </Button>
          </div>
        </div>
      </div>
    </div>
  );
}
