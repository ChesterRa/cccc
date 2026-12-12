// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import type { VoiceConversationTurn } from "../../features/codexVoice/codexVoiceProtocol";
import { parseVoiceReply, type VoiceCallLogEntry } from "../../features/codexVoice/voiceCallLog";
import { REVIEW_TARGET } from "../../features/codexVoice/voiceControllerTestSupport";
import { CodexVoiceCallLog } from "./CodexVoiceCallLog";

// Keys stay bare, with the one value a test needs to read: who a line is about.
vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (
      key: string,
      options?: {
        target?: string;
        name?: string;
        detail?: string;
        status?: string;
        topic?: string;
        asked?: string;
      },
    ) => {
      if (options?.status && options.topic) return `${options.status}：${options.topic}`;
      const value = options?.target ?? options?.name ?? options?.detail ?? options?.asked;
      return value ? `${key}|${value}` : key;
    },
  }),
}));

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
beforeEach(() => {
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
});
const render = (
  log: VoiceCallLogEntry[],
  props: {
    transcript?: VoiceConversationTurn[];
    onOpenMessage?: (g: string, e: string) => void;
    onOpenChet?: () => void;
  } = {},
) => act(async () => root.render(<CodexVoiceCallLog log={log} limit={4} {...props} />));
const lines = () => [...host.querySelectorAll<HTMLElement>("[data-voice-call-line]")];

it("lists what the call did and opens each message in its own Group", async () => {
  const onOpenMessage = vi.fn();
  await render(
    [
      {
        kind: "outcome",
        recipients: [
          {
            name: "Review",
            groupTitle: "Night shift",
            state: "recorded",
            asked: "Check the stop errors.",
            message: { groupId: "g1", eventId: "e1" },
          },
          { name: "Chet", state: "accepted", asked: "Look at the logs." },
        ],
      },
      {
        kind: "reply",
        source: { ...REVIEW_TARGET, group_id: "g2", group_title: "Day shift" },
        topic: "Stop errors",
        message: { groupId: "g2", eventId: "e9" },
      },
    ],
    { onOpenMessage },
  );
  expect(lines().map((line) => line.textContent)).toEqual([
    // The Group goes with the name, so a namesake in another Group reads apart.
    "chat:voiceRelay.recorded|chat:voiceTarget.member|Review",
    "chat:voiceRelay.accepted|Chet",
    "chat:voiceRelay.replied|chat:voiceTarget.member|Review",
  ]);
  await act(async () => lines()[0].click());
  expect(onOpenMessage).toHaveBeenLastCalledWith("g1", "e1");
  // Only a line with a message is a link; a reply opens in the Group it was sent in.
  expect(lines()[1].tagName).toBe("SPAN");
  await act(async () => lines()[2].click());
  expect(onOpenMessage).toHaveBeenLastCalledWith("g2", "e9");
});

it("shows each confirmed Chet ending and opens Chet history", async () => {
  const onOpenChet = vi.fn();
  const message = { reply_id: "record-1", source: { kind: "chet", name: "Chet" }, topic: "Check" };
  const entries = ["failed", "cancelled", "not_started", "completed_empty"].map((chet_status) => {
    const parsed = parseVoiceReply({ ...message, chet_status });
    if (!parsed) throw new Error(`Unknown Chet status ${chet_status}`);
    return parsed.entry;
  });
  await render(entries, { onOpenChet });
  expect(lines().map((line) => line.textContent)).toEqual([
    "chat:voiceRelay.chetTerminal.failed：Check",
    "chat:voiceRelay.chetTerminal.cancelled：Check",
    "chat:voiceRelay.chetTerminal.not_started：Check",
    "chat:voiceRelay.chetTerminal.completed_empty：Check",
  ]);
  await act(async () => lines()[0].click());
  expect(onOpenChet).toHaveBeenCalledTimes(1);
  expect(parseVoiceReply({ ...message, chet_status: "unconfirmed" })).toBeNull();
  expect(parseVoiceReply({ ...message, source: REVIEW_TARGET, chet_status: "failed" })).toBeNull();
});

it("keeps the latest lines, reading in full and standing out what did not land", async () => {
  await render([
    {
      kind: "outcome",
      recipients: [
        { name: "One", state: "recorded", asked: "" },
        { name: "Two", state: "rejected", asked: "", reason: "target_unavailable" },
      ],
    },
    { kind: "outcome", recipients: [], reason: "relay_busy" },
    { kind: "switched", target: { kind: "chet", name: "Chet" } },
    { kind: "switch_failed", target: REVIEW_TARGET, reason: "target_unavailable" },
  ]);
  expect(lines().map((line) => line.textContent)).toEqual([
    "chat:voiceRelay.rejectedReason|Two",
    "chat:voiceRelay.notSentReason",
    "chat:voiceTarget.switched|Chet",
    "chat:voiceTarget.switchFailed|chat:voiceTarget.member|Review",
  ]);
  expect(lines()[0].className).toContain("text-amber-700");
  expect(lines()[2].className).not.toContain("text-amber-700");
  expect(lines()[3].className).toContain("text-amber-700");
  // Why something was not sent is read in full, as a phone shows no hover title.
  expect(lines()[1].className).not.toContain("truncate");
  expect(lines()[1].className).toContain("break-words");
  expect(lines()[2].className).toContain("truncate");
  // A sentence spoken across a switch gets one plain note to say it again.
  await render([{ kind: "switch_notice", revision: 2 }]);
  expect(lines().map((line) => line.textContent)).toEqual(["chat:voiceTarget.spanNotice"]);
  expect(lines()[0].className).toContain("text-amber-700");
});

it("quotes what a request that did not land asked, keeping its reason whole", async () => {
  const long = "Rerun the stop tests on the night shift box and compare them with Monday. ".repeat(
    20,
  );
  await render([
    {
      kind: "outcome",
      recipients: [
        {
          name: "One",
          state: "rejected",
          asked: "Check the stop errors.",
          reason: "target_unavailable",
        },
        { name: "Two", state: "unconfirmed", asked: long },
        { name: "Three", state: "rejected", asked: "" },
        { name: "Four", state: "recorded", asked: "Look at the logs." },
      ],
    },
  ]);
  const quoted = (line: HTMLElement) => line.querySelector<HTMLElement>("[data-voice-call-asked]");
  expect(lines().map((line) => line.textContent)).toEqual([
    "chat:voiceRelay.rejectedReason|One" + "chat:voiceRelay.askedQuote|Check the stop errors.",
    // An unknown result stays unknown, not "not sent", and still says which request it was.
    "chat:voiceRelay.unconfirmed|Two" + `chat:voiceRelay.askedQuote|${long}`,
    "chat:voiceRelay.rejected|Three",
    "chat:voiceRelay.recorded|Four",
  ]);
  // A long request keeps two lines; the reason above it is never clipped.
  expect(quoted(lines()[1])?.className).toContain("line-clamp-2");
  expect(quoted(lines()[1])?.className).toContain("break-words");
  expect(lines()[1].className).not.toContain("truncate");
  expect(lines()[1].title).toContain(long);
  // No request text, or a line that landed, keeps the earlier single line.
  expect(quoted(lines()[2])).toBeNull();
  expect(quoted(lines()[3])).toBeNull();
});

it("tells an unknown result with no recipient apart from a request that was not sent", async () => {
  await render([
    { kind: "outcome", recipients: [], reason: "relay_result_unknown" },
    { kind: "outcome", recipients: [], reason: "relay_busy" },
  ]);
  // The host could not tell whether the request was recorded: check it, do not just say it again.
  expect(lines().map((line) => line.textContent)).toEqual([
    "chat:voiceRelay.unknownReason",
    "chat:voiceRelay.notSentReason",
  ]);
  expect(lines()[0].className).toContain("text-amber-700");
  expect(lines()[0].className).not.toContain("truncate");
});

it("folds the call's transcript, closed until asked, naming the voice", async () => {
  await render([], {
    transcript: [
      { id: "u1", role: "user", text: "Tell Review to check.", final: true, save: "saved" },
      { id: "a1", role: "assistant", text: "Sent to Review.", final: true, save: "saved" },
    ],
  });
  const toggle = host.querySelector<HTMLButtonElement>("[data-voice-call-transcript-toggle]")!;
  expect(toggle.getAttribute("aria-expanded")).toBe("false");
  expect(host.querySelector("[data-voice-call-transcript]")).toBeNull();
  await act(async () => toggle.click());
  const transcript = host.querySelector("[data-voice-call-transcript]")!;
  expect(transcript.textContent).toContain("Tell Review to check.");
  expect(transcript.textContent).toContain("modals:chet.realtimeVoice");
  expect(transcript.querySelector("[data-voice-transcript-note]")).toBeNull();
});

it("adds one plain note when lines stay on this page, or their saving is unconfirmed", async () => {
  const open = async (saves: ("saved" | "not_saved" | "unconfirmed")[]) => {
    await render([], {
      transcript: saves.map((save, index) => ({
        id: `t${index}`,
        role: "user" as const,
        text: `line ${index}`,
        final: true,
        save,
      })),
    });
    const toggle = host.querySelector<HTMLButtonElement>("[data-voice-call-transcript-toggle]")!;
    if (toggle.getAttribute("aria-expanded") === "false") await act(async () => toggle.click());
    return [...host.querySelectorAll("[data-voice-transcript-note]")].map(
      (note) => note.textContent,
    );
  };
  // A call with a member keeps its lines here by design: one neutral note, not a failure per line.
  expect(await open(["not_saved", "not_saved", "not_saved"])).toEqual([
    "chat:voiceCall.transcriptLocal",
  ]);
  expect(await open(["saved", "unconfirmed", "not_saved"])).toEqual([
    "chat:voiceCall.transcriptUnconfirmed",
  ]);
});
