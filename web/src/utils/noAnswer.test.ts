import { expect, it } from "vite-plus/test";
import i18n, { i18nReady } from "../i18n";
import { formatDaemonError } from "./daemonErrorText";
import { codedErrorText, isGatewayStatus, isTimeout, noAnswerText } from "./noAnswer";

it("speaks the interface language and leaves the code out", async () => {
  await i18nReady;
  await i18n.changeLanguage("zh");
  const message = noAnswerText("change");
  expect(message).toBe("连不上 CCCC。连上后先看看刚才那一步成了没有，再决定要不要重试。");
  expect(formatDaemonError({ code: "NETWORK_ERROR", message })).toBe(message);
  expect(codedErrorText({ code: "NETWORK_ERROR", message })).toBe(message);
  // An error CCCC itself reports keeps its code.
  expect(codedErrorText({ code: "group_not_found", message: "no such group" })).toBe(
    "group_not_found: no such group",
  );
  await i18n.changeLanguage("ja");
  expect(noAnswerText()).toBe("CCCC に接続できません。");
  await i18n.changeLanguage("en");
  expect(noAnswerText("paused")).toBe("Reconnecting to the remote workspace. This was not sent.");
});

it("takes only a proxy's answers for CCCC being away, and only a deadline for slowness", () => {
  expect([502, 503, 504, 520, 530].every(isGatewayStatus)).toBe(true);
  // CCCC's own failures and refusals keep their text.
  expect([400, 404, 413, 500, 501, 505, 519, 531].some(isGatewayStatus)).toBe(false);
  expect(isTimeout(new DOMException("signal timed out", "TimeoutError"))).toBe(true);
  expect(isTimeout(new DOMException("stopped", "AbortError"))).toBe(false);
  expect(isTimeout(new TypeError("Failed to fetch"))).toBe(false);
  expect(isTimeout(undefined)).toBe(false);
});
