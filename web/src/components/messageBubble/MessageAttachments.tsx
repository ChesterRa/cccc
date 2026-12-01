import { useEffect } from "react";
import {
  useAttachmentPreviewStore,
  useAttachmentSetShown,
} from "../../stores/useAttachmentPreviewStore";
import { classNames } from "../../utils/classNames";
import { buildMessageAttachmentLinks } from "../../utils/messageAttachmentLinks";
import {
  attachmentDocumentKind,
  isAudioAttachment,
  isImageAttachment,
  isSvgAttachment,
  isVideoAttachment,
} from "../../utils/messageAttachments";
import { FileIcon } from "../Icons";
import { AudioAttachments } from "./AudioAttachments";
import { DocumentAttachment } from "./DocumentAttachment";
import { ImagePreview } from "./ImagePreview";
import { VideoPreview } from "./VideoPreview";
import { AuthenticatedDownloadLink } from "../AuthenticatedDownloadLink";
import {
  openAttachmentResource,
  type MessageAttachmentSource,
} from "../resourcePanel/openAttachmentResource";
import { type PlacedAttachment, previewItems } from "./attachmentPreviewItems";

const FILE_PILL_CLASS = classNames(
  "inline-flex max-w-full items-center gap-2 rounded-full px-2.5 py-1.5 text-xs transition-colors",
  "border border-[var(--glass-border-subtle)] bg-transparent text-[var(--color-text-secondary)] hover:bg-[var(--glass-tab-bg)]",
);

export function MessageAttachments({
  attachments,
  blobGroupId,
  panelGroupId,
  sender,
  sentAt,
  isUserMessage,
  isDark,
  attachmentKeyPrefix,
  sourceEventId = "",
  downloadTitle,
  compact = false,
}: {
  attachments: PlacedAttachment[];
  blobGroupId: string;
  panelGroupId: string;
  sender?: string;
  sentAt?: string;
  isUserMessage: boolean;
  isDark: boolean;
  attachmentKeyPrefix: string;
  sourceEventId?: string;
  downloadTitle: (name: string) => string;
  /** One row for compact lists: image thumbnails, then files; video opens in the page. */
  compact?: boolean;
}) {
  const imageAttachments = attachments.filter((attachment) => isImageAttachment(attachment));
  const videoAttachments = attachments.filter((attachment) => isVideoAttachment(attachment));
  const audioAttachments = attachments.filter((attachment) => isAudioAttachment(attachment));
  const fileAttachments = attachments.filter(
    (attachment) =>
      !isImageAttachment(attachment) &&
      !isVideoAttachment(attachment) &&
      !isAudioAttachment(attachment),
  );
  const useImageGrid = imageAttachments.length > 1;
  const where = (attachment: PlacedAttachment) => ({
    blobGroupId,
    messageKey: attachmentKeyPrefix,
    sender,
    sentAt,
    eventId: sourceEventId,
    index: attachment.sourceIndex ?? attachments.indexOf(attachment),
    blobPath: attachment.path || "",
    localPreviewUrl: attachment.path ? undefined : attachment.local_preview_url || undefined,
  });
  // The attachments the page can show, in the message's own order rather than the order of the
  // sections below; audio plays in place and other files download.
  const siblings = previewItems(attachments, blobGroupId, where);
  const sourceFor = (attachment: PlacedAttachment): MessageAttachmentSource => ({
    panelGroupId,
    ...where(attachment),
    siblings,
  });
  // A preview or tab showing one of these attachments steps through the current list, such as
  // the stored copies once an upload is confirmed.
  const shown = useAttachmentSetShown(panelGroupId, attachmentKeyPrefix);
  useEffect(() => {
    if (shown && blobGroupId)
      useAttachmentPreviewStore.getState().remember(panelGroupId, attachmentKeyPrefix, siblings);
  }, [attachmentKeyPrefix, blobGroupId, panelGroupId, shown, siblings]);

  if (attachments.length <= 0 || !blobGroupId) return null;

  const linksFor = (attachment: PlacedAttachment, fallbackLabel: string) =>
    buildMessageAttachmentLinks({
      groupId: blobGroupId,
      path: attachment.path,
      title: attachment.title,
      localPreviewUrl: attachment.local_preview_url,
      fallbackLabel,
    });
  const renderFile = (attachment: PlacedAttachment, index: number) => {
    const links = linksFor(attachment, "file");
    const documentKind = attachmentDocumentKind(attachment);
    if (documentKind) {
      return (
        <DocumentAttachment
          key={`file:${attachmentKeyPrefix}:${index}`}
          resource={sourceFor(attachment)}
          kind={documentKind}
          downloadHref={links.downloadHref}
          downloadName={links.downloadName}
          label={links.label}
          downloadTitle={downloadTitle(links.label)}
        />
      );
    }
    return (
      <AuthenticatedDownloadLink
        key={`file:${attachmentKeyPrefix}:${index}`}
        href={links.downloadHref}
        className={FILE_PILL_CLASS}
        title={downloadTitle(links.label)}
        download={links.downloadName}
      >
        <FileIcon size={13} className="opacity-60 flex-shrink-0" />
        <span className="truncate font-medium" style={{ color: "var(--color-text-primary)" }}>
          {links.label}
        </span>
      </AuthenticatedDownloadLink>
    );
  };

  if (compact) {
    return (
      <div
        className="mt-1.5 flex max-w-full flex-wrap items-center gap-1.5"
        data-message-attachments
      >
        {imageAttachments.map((attachment, index) => {
          const links = linksFor(attachment, "image");
          return (
            <ImagePreview
              key={`img:${attachmentKeyPrefix}:${index}`}
              resource={sourceFor(attachment)}
              href={links.previewHref}
              downloadHref={links.downloadHref}
              downloadName={links.downloadName}
              alt={links.label}
              isSvg={isSvgAttachment(attachment)}
              isUserMessage={isUserMessage}
              isDark={isDark}
              layout="thumb"
            />
          );
        })}
        {videoAttachments.map((attachment, index) => {
          const links = linksFor(attachment, "video");
          return (
            <button
              key={`video:${attachmentKeyPrefix}:${index}`}
              type="button"
              className={FILE_PILL_CLASS}
              onClick={() => openAttachmentResource(sourceFor(attachment), "video", links.label)}
              title={links.label}
            >
              <FileIcon size={13} className="opacity-60 flex-shrink-0" />
              <span className="truncate font-medium" style={{ color: "var(--color-text-primary)" }}>
                {links.label}
              </span>
            </button>
          );
        })}
        {[...audioAttachments, ...fileAttachments].map(renderFile)}
      </div>
    );
  }

  return (
    <div className="mt-3" data-message-attachments>
      {imageAttachments.length > 0 && (
        <div
          className={classNames(
            "items-start gap-2",
            useImageGrid
              ? "grid w-full max-w-[20.5rem] grid-cols-2 sm:max-w-[22.5rem]"
              : "flex max-w-[min(100%,30rem,82vw)] flex-col gap-3",
            !useImageGrid && !isUserMessage && "w-[min(30rem,82vw)]",
          )}
        >
          {imageAttachments.map((attachment, index) => {
            const links = buildMessageAttachmentLinks({
              groupId: blobGroupId,
              path: attachment.path,
              title: attachment.title,
              localPreviewUrl: attachment.local_preview_url,
              fallbackLabel: "image",
            });
            return (
              <div
                key={`img:${attachmentKeyPrefix}:${index}`}
                className={classNames(
                  "flex flex-col",
                  useImageGrid ? "min-w-0 w-full" : "w-full max-w-[min(30rem,82vw)]",
                )}
              >
                <ImagePreview
                  resource={sourceFor(attachment)}
                  href={links.previewHref}
                  downloadHref={links.downloadHref}
                  downloadName={links.downloadName}
                  alt={links.label}
                  isSvg={isSvgAttachment(attachment)}
                  isUserMessage={isUserMessage}
                  isDark={isDark}
                  layout={useImageGrid ? "grid" : "hero"}
                />
              </div>
            );
          })}
        </div>
      )}
      {videoAttachments.length > 0 && (
        <div
          className={classNames(
            "flex max-w-full flex-col items-start gap-3",
            !isUserMessage && "w-[min(30rem,82vw)]",
            imageAttachments.length > 0 && "mt-3",
          )}
        >
          {videoAttachments.map((attachment, index) => {
            const links = buildMessageAttachmentLinks({
              groupId: blobGroupId,
              path: attachment.path,
              title: attachment.title,
              localPreviewUrl: attachment.local_preview_url,
              fallbackLabel: "video",
            });
            return (
              <VideoPreview
                key={`video:${attachmentKeyPrefix}:${index}`}
                resource={sourceFor(attachment)}
                href={links.previewHref}
                downloadHref={links.downloadHref}
                downloadName={links.downloadName}
                label={links.label}
                downloadTitle={downloadTitle(links.label)}
              />
            );
          })}
        </div>
      )}
      {audioAttachments.length > 0 && (
        <div
          className={classNames(
            (imageAttachments.length > 0 || videoAttachments.length > 0) && "mt-3",
          )}
        >
          <AudioAttachments
            attachments={audioAttachments}
            blobGroupId={blobGroupId}
            attachmentKeyPrefix={attachmentKeyPrefix}
            downloadTitle={downloadTitle}
          />
        </div>
      )}
      {fileAttachments.length > 0 && (
        <div
          className={classNames(
            "flex max-w-full flex-wrap items-start gap-2",
            (imageAttachments.length > 0 ||
              videoAttachments.length > 0 ||
              audioAttachments.length > 0) &&
              "mt-3",
          )}
        >
          {fileAttachments.map(renderFile)}
        </div>
      )}
    </div>
  );
}
