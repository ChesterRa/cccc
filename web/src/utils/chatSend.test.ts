import { afterEach, expect, it } from "vite-plus/test";

import i18n, { i18nReady } from "../i18n";
import { formatSendMessageError } from "./chatSend";

afterEach(async () => {
  await i18nReady;
  await i18n.changeLanguage("en");
});

it("distinguishes an unconfirmed response from a confirmed rejection", () => {
  for (const code of ["NETWORK_ERROR", "EMPTY_RESPONSE", "PARSE_ERROR"]) {
    expect(formatSendMessageError({ code, message: "fetch failed", t: (key) => key })).toBe(
      "sendResultUnknown",
    );
  }
  expect(
    formatSendMessageError({ code: "permission_denied", message: "Not allowed", t: (key) => key }),
  ).toBe("permission_denied: Not allowed");
});

it("localizes attachment-size rejection from client or server", () => {
  for (const message of [
    "Attachments exceed 100 MiB in total.",
    "combined files exceed the message attachment limit",
    "Connect attachments exceed 10 MiB in total",
  ]) {
    expect(formatSendMessageError({ code: "attachment_too_large", message, t: (key) => key })).toBe(
      "attachmentsTooLarge",
    );
  }
});

it("routes mapped daemon errors through formatDaemonError while preserving original codes", async () => {
  await i18nReady;
  await i18n.changeLanguage("zh");
  const formatted = formatSendMessageError({
    code: "no_enabled_recipients",
    message: "No recipients remain after excluding the sender",
    t: (key) => key,
  });
  expect(formatted).not.toContain("No recipients remain");
  expect(formatted).toContain("（no_enabled_recipients）");
});

it("reads a proxy's error page the same for a plain send as for one with an attachment", () => {
  const t = (key: string) => key;
  // What the two request paths hand back for the same 404 or 413 page.
  const plain = formatSendMessageError({
    code: "HTTP_ERROR",
    message: "Server returned 413 Payload Too Large: <html>local test response</html>",
    t,
  });
  const withAttachment = formatSendMessageError({
    code: "PARSE_ERROR",
    message: "Invalid JSON response: <html>local test response</html>",
    t,
  });
  expect(plain).toBe("sendResultUnknown");
  expect(plain).toBe(withAttachment);
  // A refusal CCCC itself reports keeps its own words.
  expect(
    formatSendMessageError({ code: "permission_denied", message: "Not allowed", t }),
  ).toContain("Not allowed");
});
