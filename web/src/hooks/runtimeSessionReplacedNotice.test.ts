import { afterEach, expect, it, vi } from "vite-plus/test";
import i18n from "../i18n";
import { useUIStore } from "../stores";
import { errorReadingMs } from "../stores/useUIStore";
import { noticeGroupStart, noticeRuntimeSessionReplaced } from "./runtimeSessionReplacedNotice";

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

  noticeGroupStart(nameOf, {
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

  noticeGroupStart(nameOf, { group: {} });
  noticeGroupStart(nameOf, { runtime_sessions_replaced: [] });
  noticeGroupStart(nameOf, undefined);
  expect(notice).toHaveBeenCalledTimes(1);
});

it("reports members skipped on a retired runtime in the same notice as replaced sessions", async () => {
  const notice = vi.fn();
  useUIStore.setState({ showNotice: notice });
  await i18n.changeLanguage("en");
  const nameOf = (actorId: string) => (actorId === "old" ? "Old Lead" : actorId);

  noticeGroupStart(nameOf, {
    skipped_retired_actor_ids: ["old", 7],
    runtime_sessions_replaced: [{ actor_id: "rev", at: "2026-12-01T03:00:00Z", reasons: [] }],
  });

  expect(notice).toHaveBeenCalledTimes(1);
  const message = notice.mock.calls[0][0].message as string;
  expect(message).toContain(i18n.t("layout:groupRun.retiredSkipped", { names: "Old Lead" }));
  expect(message).toContain("rev started a new conversation");

  noticeGroupStart(nameOf, { skipped_retired_actor_ids: [] });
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

  noticeGroupStart(nameOf, { failed_actors: [missing] });
  expect(notice).toHaveBeenLastCalledWith({ message: one, durationMs: errorReadingMs(one) });
  noticeGroupStart(nameOf, {
    failed_actors: [missing, { actor_id: "d", reason: "profile_missing" }, null, { reason: "x" }],
  });
  expect(notice.mock.calls[1][0].message).toBe(two);
  noticeGroupStart(nameOf, { failed_actors: [missing] }, "Other");
  expect(notice).toHaveBeenLastCalledWith({
    message: `Other: ${one}`,
    durationMs: errorReadingMs(`Other: ${one}`),
  });
  // The daemon's list is open: a later reason still names the member.
  noticeGroupStart(nameOf, { failed_actors: [{ actor_id: "c", reason: "a_later_reason" }] });
  expect(notice.mock.calls[3][0].message).toContain("小C");
  expect(notice.mock.calls[3][0].message).not.toContain("a_later_reason");
});
