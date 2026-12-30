import i18n from "i18next";

/** Failures of the request itself: CCCC never answered, whatever stood in for it did. */
export const NO_ANSWER_CODES: ReadonlySet<string> = new Set([
  "NETWORK_ERROR",
  "EMPTY_RESPONSE",
  "HTTP_ERROR",
  "PARSE_ERROR",
]);

const FALLBACK = {
  read: "Can't reach CCCC.",
  change:
    "Can't reach CCCC. Once it is back, check whether this went through before you try again.",
  paused: "Reconnecting to the remote workspace. This was not sent.",
  slow: "CCCC did not answer in time.",
  slowChange: "CCCC did not answer in time. Check whether this went through before you try again.",
};

/** The caller's own deadline ran out: CCCC may have been reached and simply be slow. */
export const isTimeout = (error: unknown) =>
  !!error && typeof error === "object" && (error as { name?: unknown }).name === "TimeoutError";

/** A proxy in front of CCCC answers with these while CCCC itself is away. */
export const isGatewayStatus = (status: number) =>
  status === 502 || status === 503 || status === 504 || (status >= 520 && status <= 530);

/**
 * What a person reads when CCCC could not be reached. The browser's own words for it are English
 * and technical, and a proxy's are a web page. A change may have gone through all the same.
 */
export function noAnswerText(
  what: "read" | "change" | "paused" | "slow" | "slowChange" = "read",
  httpStatus?: number,
): string {
  const key = `common:noAnswer.${what}`;
  const text = i18n.isInitialized && i18n.exists(key) ? i18n.t(key) : FALLBACK[what];
  return httpStatus ? `${text} (HTTP ${httpStatus})` : text;
}

/** `code: message`; without an answer from CCCC the message stands on its own. */
export function codedErrorText(error: { code?: unknown; message?: unknown }): string {
  const code = String(error.code || "").trim();
  const message = String(error.message || "").trim();
  return code && message && !NO_ANSWER_CODES.has(code) ? `${code}: ${message}` : message || code;
}
