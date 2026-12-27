// @vitest-environment happy-dom
import { afterEach, expect, it, onTestFinished, vi } from "vite-plus/test";
import i18n from "../i18n";
import { useUIStore } from "../stores";
import { errorReadingMs } from "../stores/useUIStore";
import {
  closeOutdatedNotice,
  noticeGroupStart,
  noticeRuntimeSessionReplaced,
  showStartError,
} from "./runtimeSessionReplacedNotice";

const uiBefore = useUIStore.getState();

afterEach(async () => {
  useUIStore.setState(uiBefore, true);
  await i18n.changeLanguage("en");
});

it("says once, with the reasons it knows, that a start began a new conversation", async () => {
  const notice = vi.fn();
  useUIStore.setState({ showNotice: notice });
  await i18n.changeLanguage("en");

  noticeRuntimeSessionReplaced("Reviewer", {
    runtime_session_replaced: {
      at: "2026-11-21T04:26:48Z",
      reasons: ["command", "model", "a_future_reason"],
    },
  });

  expect(notice).toHaveBeenCalledTimes(1);
  const message = notice.mock.calls[0][0].message as string;
  expect(message).toContain("Reviewer started a new conversation");
  expect(message).toContain(i18n.t("actors:runtimeSessionReplacedReason.command"));
  expect(message).toContain(i18n.t("actors:runtimeSessionReplacedReason.model"));
  expect(message).not.toContain("a_future_reason");
});

it("stays silent when the start resumed the saved conversation or the result is not an object", () => {
  const notice = vi.fn();
  useUIStore.setState({ showNotice: notice });

  noticeRuntimeSessionReplaced("Reviewer", { actor: { id: "reviewer" } });
  noticeRuntimeSessionReplaced("Reviewer", undefined);
  noticeRuntimeSessionReplaced("Reviewer", "unexpected");

  expect(notice).not.toHaveBeenCalled();
});

it("names each member a Group start replaced, in one notice, and stays silent otherwise", async () => {
  const notice = vi.fn();
  useUIStore.setState({ showNotice: notice });
  await i18n.changeLanguage("en");
  const nameOf = (actorId: string) => (actorId === "rev" ? "Reviewer" : actorId);

  noticeGroupStart("g", nameOf, {
    group: {},
    runtime_sessions_replaced: [
      { actor_id: "rev", at: "2026-11-21T10:00:00Z", reasons: ["model"] },
      { actor_id: "impl", at: "2026-11-21T10:00:01Z", reasons: [] },
      { at: "2026-11-21T10:00:02Z", reasons: ["command"] },
    ],
  });

  expect(notice).toHaveBeenCalledTimes(1);
  const message = notice.mock.calls[0][0].message as string;
  expect(message).toContain("Reviewer started a new conversation");
  expect(message).toContain(i18n.t("actors:runtimeSessionReplacedReason.model"));
  expect(message).toContain("impl started a new conversation");
  expect(message).not.toContain(i18n.t("actors:runtimeSessionReplacedReason.command"));

  noticeGroupStart("g", nameOf, { group: {} });
  noticeGroupStart("g", nameOf, { runtime_sessions_replaced: [] });
  noticeGroupStart("g", nameOf, undefined);
  expect(notice).toHaveBeenCalledTimes(1);
});

it("reports members skipped on a retired runtime in the same notice as replaced sessions", async () => {
  const notice = vi.fn();
  useUIStore.setState({ showNotice: notice });
  await i18n.changeLanguage("en");
  const nameOf = (actorId: string) => (actorId === "old" ? "Old Lead" : actorId);

  noticeGroupStart("g", nameOf, {
    skipped_retired_actor_ids: ["old", 7],
    runtime_sessions_replaced: [{ actor_id: "rev", at: "2026-12-01T03:00:00Z", reasons: [] }],
  });

  expect(notice).toHaveBeenCalledTimes(1);
  const message = notice.mock.calls[0][0].message as string;
  expect(message).toContain(i18n.t("layout:groupRun.retiredSkipped", { names: "Old Lead" }));
  expect(message).toContain("rev started a new conversation");

  noticeGroupStart("g", nameOf, { skipped_retired_actor_ids: [] });
  expect(notice).toHaveBeenCalledTimes(1);
});

it.each([
  [
    "zh",
    "未启动：小C，没找到它的命令。单独启动这位，可以看到完整原因。",
    "未启动：小C，没找到它的命令。\n未启动：d，它用的配置（Profile）不见了。逐位单独启动，可以看到完整原因。",
  ],
  [
    "en",
    "Not started: 小C (its command was not found). Start it on its own to see the full error.",
    "Not started: 小C (its command was not found).\nNot started: d (its profile is missing). Start each on its own to see the full error.",
  ],
])("names the members a Group start left out and why, in %s", async (language, one, two) => {
  const notice = vi.fn();
  useUIStore.setState({ showNotice: notice });
  await i18n.changeLanguage(language);
  const nameOf = (actorId: string) => (actorId === "c" ? "小C" : actorId);
  const missing = { actor_id: "c", reason: "command_not_found" };

  noticeGroupStart("g", nameOf, { failed_actors: [missing] });
  expect(notice).toHaveBeenLastCalledWith({ message: one, durationMs: errorReadingMs(one) });
  noticeGroupStart("g", nameOf, {
    failed_actors: [missing, { actor_id: "d", reason: "profile_missing" }, null, { reason: "x" }],
  });
  expect(notice.mock.calls[1][0].message).toBe(two);
  noticeGroupStart("g", nameOf, { failed_actors: [missing] }, "Other");
  expect(notice).toHaveBeenLastCalledWith({
    message: `Other: ${one}`,
    durationMs: errorReadingMs(`Other: ${one}`),
  });
  // The daemon's list is open: a later reason still names the member.
  noticeGroupStart("g", nameOf, { failed_actors: [{ actor_id: "c", reason: "a_later_reason" }] });
  expect(notice.mock.calls[3][0].message).toContain("小C");
  expect(notice.mock.calls[3][0].message).not.toContain("a_later_reason");
});

const outdated = { actor_id: "o", reason: "command_outdated" };

it("keeps a notice about a CLI that is too old until it is closed, with the way to update it", async () => {
  const opened = vi.spyOn(window, "open").mockReturnValue(null);
  onTestFinished(() => opened.mockRestore());
  const nameOf = (actorId: string) => (actorId === "o" ? "小O" : actorId);
  for (const [language, message, action, page] of [
    [
      "zh",
      "未启动：小O，它的命令行版本太旧。",
      "怎么升级",
      "https://chesterra.github.io/cccc/guide/getting-started/index-zh#update-your-cli",
    ],
    [
      "en",
      "Not started: 小O (its CLI is too old).",
      "How to update",
      "https://chesterra.github.io/cccc/guide/getting-started/#update-your-cli",
    ],
  ]) {
    await i18n.changeLanguage(language);
    noticeGroupStart("g", nameOf, { failed_actors: [outdated] });
    const shown = useUIStore.getState().notice;
    expect(shown).toMatchObject({ message, actionLabel: action });
    expect(shown?.durationMs).toBeUndefined();
    shown?.onAction?.();
    expect(opened).toHaveBeenLastCalledWith(page, "_blank", "noopener,noreferrer");
  }
  // Someone whose start failed for another reason still gets the way to its full error.
  noticeGroupStart("g", nameOf, {
    failed_actors: [outdated, { actor_id: "d", reason: "command_not_found" }],
  });
  expect(useUIStore.getState().notice?.message).toBe(
    "Not started: 小O (its CLI is too old).\nNot started: d (its command was not found). Start each on its own to see the full error.",
  );
  expect(useUIStore.getState().notice?.actionLabel).toBe("How to update");
});

it("says the same when one member is started, and leaves every other failure as it was", async () => {
  await i18n.changeLanguage("en");
  const raw = { code: "io_error", message: "runtime_error: OpenCode 1.19.6 is unsupported" };
  showStartError("g", "小O", { ...raw, details: { failed_actors: [outdated] } });
  expect(useUIStore.getState().notice?.message).toBe("Not started: 小O (its CLI is too old).");
  expect(useUIStore.getState().errorMsg).toBe("");
  for (const details of [
    undefined,
    { failed_actors: [{ actor_id: "o", reason: "process_not_started" }] },
  ]) {
    showStartError("g", "小O", { ...raw, details }, { groupId: "g", actorId: "o" });
    expect(useUIStore.getState().errorMsg).toBe(
      "io_error: runtime_error: OpenCode 1.19.6 is unsupported",
    );
    expect(useUIStore.getState().errorOrigin).toEqual({ groupId: "g", actorId: "o" });
    useUIStore.getState().dismissError();
  }
});

it("takes the notice back only for another start of its own members", () => {
  const nameOf = (actorId: string) => actorId;
  const show = () => noticeGroupStart("g", nameOf, { failed_actors: [outdated] });
  show();
  closeOutdatedNotice("other");
  closeOutdatedNotice("g", "codex");
  expect(useUIStore.getState().notice).not.toBeNull();
  closeOutdatedNotice("g", "o");
  expect(useUIStore.getState().notice).toBeNull();
  show();
  closeOutdatedNotice("g");
  expect(useUIStore.getState().notice).toBeNull();
  // It also names those who did not start for another reason, so their next start counts too.
  noticeGroupStart("g", nameOf, {
    failed_actors: [outdated, { actor_id: "d", reason: "command_not_found" }],
  });
  closeOutdatedNotice("g", "d");
  expect(useUIStore.getState().notice).toBeNull();
  // A later notice about something else is not its to close.
  show();
  useUIStore.getState().showNotice({ message: "Copied" });
  closeOutdatedNotice("g");
  expect(useUIStore.getState().notice?.message).toBe("Copied");
});
