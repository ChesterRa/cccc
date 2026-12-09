// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import type {
  CodexVoiceSessionController,
  MemberVoiceTrialStart,
} from "../codexVoice/useCodexVoiceSessionController";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, options?: { name?: string }) =>
      options?.name ? `${key}:${options.name}` : key,
  }),
}));
const api = vi.hoisted(() => ({
  sendMessage: vi.fn(),
  fetchLedgerTail: vi.fn(),
  fetchLedgerStatuses: vi.fn(),
}));
vi.mock("../../services/api", () => api);

import { useGroupStore } from "../../stores/useGroupStore";
import { useUIStore } from "../../stores/useUIStore";
import { MEMBER_TRIAL_INSTRUCTIONS, MemberTrialPanel } from "./MemberTrialPanel";

// The fixture wording the isolated checks use; the product value waits for the user's approval.
const FIXTURE_INSTRUCTIONS = "Wait for the user.";

const actors = [
  { id: "alpha", title: "Alpha", generation: "ga", running: true, enabled: true, runtime: "codex" },
  { id: "beta", title: "Beta", generation: "gb", running: true, enabled: true, runtime: "claude" },
  { id: "idle", title: "Idle", generation: "gi", running: false, enabled: true, runtime: "codex" },
  {
    id: "web",
    title: "Web",
    generation: "gw",
    running: true,
    enabled: true,
    runtime: "grok_web_model",
  },
];

let host: HTMLDivElement;
let root: Root;
let trial: MemberVoiceTrialStart | null;
let controller: CodexVoiceSessionController;

function makeController(inCall: boolean): CodexVoiceSessionController {
  return {
    call: inCall
      ? {
          generation: "gen-1",
          mode: "persona",
          connected: true,
          voice: "v",
          analyst_generation: null,
        }
      : null,
    owned: inCall,
    isEngaged: inCall,
    error: "",
    startMemberTrial: vi.fn(async (next: MemberVoiceTrialStart) => {
      trial = next;
    }),
    readMemberTrialStatus: vi.fn(() => false),
    disconnect: vi.fn(async () => undefined),
  } as unknown as CodexVoiceSessionController;
}

async function render(inCall: boolean, groupId = "g1", instructions = FIXTURE_INSTRUCTIONS) {
  const next = makeController(inCall);
  // One start mock across renders, so a click before the call began stays observable.
  controller = {
    ...next,
    startMemberTrial: controller?.startMemberTrial ?? next.startMemberTrial,
  } as CodexVoiceSessionController;
  await act(async () =>
    root.render(
      <MemberTrialPanel controller={controller} groupId={groupId} instructions={instructions} />,
    ),
  );
}

const button = (selector: string) => document.querySelector<HTMLButtonElement>(selector)!;
const text = () => host.textContent || "";
/** The Group's own record of the sent message, as the send answer carries it. */
const recordedAnswer =
  (eventId: string, recipient = "") =>
  (groupId: string, said: string, to: string[], _files: unknown, _mode: string, clientId: string) =>
    Promise.resolve({
      ok: true,
      result: {
        event: {
          id: eventId,
          kind: "chat.message",
          by: "user",
          group_id: groupId,
          data: { client_id: clientId, text: said, to: recipient ? [recipient] : to },
        },
      },
    });
const speak = async (phase: "started" | "partial" | "final", turnId?: string, said?: string) => {
  await act(async () =>
    trial!.onSpeech(
      phase === "final"
        ? { generation: "gen-1", phase, ...(turnId ? { turnId } : {}), text: said ?? "" }
        : { generation: "gen-1", phase, ...(turnId ? { turnId } : {}) },
    ),
  );
};

async function startTrial() {
  await render(false);
  await act(async () => button("[data-member-voice-trial-start]").click());
  await render(true);
}

beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  host = document.createElement("div");
  document.body.appendChild(host);
  root = createRoot(host);
  trial = null;
  controller = undefined as unknown as CodexVoiceSessionController;
  useGroupStore.setState({
    actors: actors as never,
    groupDoc: { group_id: "g1", state: "active" } as never,
    chatByGroup: { g1: { events: [] } } as never,
  });
  useUIStore.setState({ isWebAdmin: true });
  api.sendMessage.mockReset();
  api.fetchLedgerTail.mockReset();
  api.fetchLedgerStatuses.mockReset();
  api.fetchLedgerStatuses.mockResolvedValue({ ok: true, result: { statuses: {} } });
});

afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
});

it("starts a Persona trial call only when the administrator clicks start", async () => {
  await render(false);
  expect(controller.startMemberTrial).not.toHaveBeenCalled();
  await act(async () => button("[data-member-voice-trial-start]").click());
  expect(controller.startMemberTrial).toHaveBeenCalledTimes(1);
  expect(trial?.applicationContext).toEqual({
    id: "member-voice-trial",
    instructions: FIXTURE_INSTRUCTIONS,
    mode: "persona",
  });
  await render(false, "");
  expect(button("[data-member-voice-trial-start]").disabled).toBe(true);
});

it("uses the reviewed instruction verbatim, and cannot start with an empty one", async () => {
  // Pins the exact text sent to the model as the session instruction.
  expect(MEMBER_TRIAL_INSTRUCTIONS).toBe(
    "Listen quietly while the user dictates. The user confirms the recipient and text in CCCC, which sends the message to that member. Speak only when CCCC supplies a status update. Read the status sentence in the user's language, keeping the member name and the stated result. Then listen again.",
  );
  await act(async () =>
    root.render(<MemberTrialPanel controller={makeController(false)} groupId="g1" />),
  );
  await act(async () => button("[data-member-voice-trial-start]").click());
  expect(trial?.applicationContext.instructions).toBe(MEMBER_TRIAL_INSTRUCTIONS);

  trial = null;
  controller = undefined as unknown as CodexVoiceSessionController;
  await render(false, "g1", "");
  expect(button("[data-member-voice-trial-start]").disabled).toBe(true);
  expect(text()).toContain("memberVoiceTrial.pendingInstructions");
  await act(async () => button("[data-member-voice-trial-start]").click());
  expect(controller.startMemberTrial).not.toHaveBeenCalled();
});

it("sends one confirmed segment to the member it was spoken to and follows its record", async () => {
  await startTrial();
  // Only running local members are offered; a stopped member and a Web Model agent are not.
  expect(
    [...document.querySelectorAll("[data-member-voice-target]")].map((n) =>
      n.getAttribute("data-member-voice-target"),
    ),
  ).toEqual(["alpha", "beta"]);
  await act(async () => button('[data-member-voice-target="alpha"]').click());
  await speak("started", "t1");
  await speak("final", "t1", "run the tests");
  expect(text()).toContain("memberVoiceTrial.draftTo:Alpha");
  expect(text()).toContain("run the tests");

  api.sendMessage.mockImplementationOnce(recordedAnswer("e1"));
  await act(async () => button("[data-member-voice-send]").click());
  expect(api.sendMessage).toHaveBeenCalledTimes(1);
  const [groupId, said, to, files, mode, clientId] = api.sendMessage.mock.calls[0];
  expect([groupId, said, to, files, mode]).toEqual([
    "g1",
    "run the tests",
    ["alpha"],
    undefined,
    "send",
  ]);
  expect(clientId).toBeTruthy();
  expect(document.querySelector("[data-member-voice-send]")).toBeNull();
  expect(text()).toContain("memberVoiceTrial.status.submitted:Alpha");

  // Delivery and the reply come from the Group's own records, for the original recipient.
  await act(async () =>
    useGroupStore.setState({
      chatByGroup: {
        g1: {
          events: [
            {
              id: "e1",
              kind: "chat.message",
              by: "user",
              group_id: "g1",
              data: { client_id: clientId, text: "run the tests", to: ["alpha"] },
              _obligation_status: {
                alpha: { delivery_state: "accepted", delivery_evidence: "terminal_written" },
              },
            },
          ],
        },
      } as never,
    }),
  );
  expect(text()).toContain("memberVoiceTrial.status.terminal:Alpha");
  await act(async () => button('[data-member-voice-target="beta"]').click());
  await act(async () =>
    useGroupStore.setState((state) => ({
      chatByGroup: {
        g1: {
          events: [
            ...(state.chatByGroup as never as { g1: { events: unknown[] } }).g1.events,
            { id: "r1", kind: "chat.message", by: "alpha", data: { reply_to: "e1", text: "done" } },
          ],
        },
      } as never,
    })),
  );
  expect(text()).toContain("memberVoiceTrial.status.replied:Alpha");
});

it("keeps a lost answer unknown until a bounded read of the Group finds the record", async () => {
  await startTrial();
  await act(async () => button('[data-member-voice-target="alpha"]').click());
  await speak("started", "t1");
  await speak("final", "t1", "check it");
  let resolveTail: (value: unknown) => void = () => undefined;
  api.fetchLedgerTail.mockReturnValueOnce(new Promise((resolve) => (resolveTail = resolve)));
  api.sendMessage.mockResolvedValueOnce({
    ok: false,
    error: { code: "daemon_unavailable", message: "lost" },
  });
  await act(async () => button("[data-member-voice-send]").click());
  expect(text()).toContain("memberVoiceTrial.status.unknown:Alpha");
  const clientId = api.sendMessage.mock.calls[0][5];
  await act(async () =>
    resolveTail({
      ok: true,
      result: {
        events: [
          // Same request key but another recipient is not this message.
          {
            id: "e8",
            kind: "chat.message",
            by: "user",
            group_id: "g1",
            data: { client_id: clientId, text: "check it", to: ["beta"] },
          },
          {
            id: "e9",
            kind: "chat.message",
            by: "user",
            group_id: "g1",
            data: { client_id: clientId, text: "check it", to: ["alpha"] },
          },
        ],
      },
    }),
  );
  expect(text()).toContain("memberVoiceTrial.status.submitted:Alpha");
});

it("asks who gets a segment when the member changed while it was being said", async () => {
  await startTrial();
  await act(async () => button('[data-member-voice-target="alpha"]').click());
  await speak("partial");
  await act(async () => button('[data-member-voice-target="beta"]').click());
  await speak("started", "t2");
  await speak("final", "t2", "status please");
  expect(text()).toContain("memberVoiceTrial.choose.switched");
  expect(button("[data-member-voice-send]").disabled).toBe(true);
  await act(async () => button('[data-member-voice-choose="beta"]').click());
  api.sendMessage.mockImplementationOnce(recordedAnswer("e2"));
  await act(async () => button("[data-member-voice-send]").click());
  expect(api.sendMessage.mock.calls[0][2]).toEqual(["beta"]);
});

it("reads the latest status line through the session and says when it cannot", async () => {
  await startTrial();
  await act(async () => button('[data-member-voice-target="alpha"]').click());
  await speak("started", "t1");
  await speak("final", "t1", "go");
  api.sendMessage.mockImplementationOnce(recordedAnswer("e1"));
  await act(async () => button("[data-member-voice-send]").click());
  await act(async () => button("[data-member-voice-read-status]").click());
  expect(controller.readMemberTrialStatus).toHaveBeenCalledWith(
    "memberVoiceTrial.status.submitted:Alpha",
  );
  expect(text()).toContain("memberVoiceTrial.readStatusUnavailable");
});

it("does not send when the member was replaced after the segment began", async () => {
  await startTrial();
  await act(async () => button('[data-member-voice-target="alpha"]').click());
  await speak("started", "t1");
  await speak("final", "t1", "deploy");
  await act(async () =>
    useGroupStore.setState({
      actors: actors.map((a) => (a.id === "alpha" ? { ...a, generation: "ga-2" } : a)) as never,
    }),
  );
  await act(async () => button("[data-member-voice-send]").click());
  expect(api.sendMessage).not.toHaveBeenCalled();
  expect(text()).toContain("memberVoiceTrial.memberChanged:Alpha");
});

it("treats an answer that names another recipient as unknown until the record settles it", async () => {
  await startTrial();
  await act(async () => button('[data-member-voice-target="alpha"]').click());
  await speak("started", "t1");
  await speak("final", "t1", "ship it");
  api.fetchLedgerTail.mockResolvedValueOnce({ ok: true, result: { events: [] } });
  api.sendMessage.mockImplementationOnce(recordedAnswer("e5", "beta"));
  await act(async () => button("[data-member-voice-send]").click());
  expect(text()).toContain("memberVoiceTrial.status.unknown:Alpha");
  expect(api.fetchLedgerTail).toHaveBeenCalledWith("g1", expect.any(Number));
});

it("does not select or send unless the Group is active and running, since a send would wake it", async () => {
  await startTrial();
  await act(async () => button('[data-member-voice-target="alpha"]').click());
  await speak("started", "t1");
  await speak("final", "t1", "later");
  await act(async () =>
    useGroupStore.setState({ groupDoc: { group_id: "g1", state: "paused" } as never }),
  );
  expect(text()).toContain("memberVoiceTrial.groupInactive");
  expect(button('[data-member-voice-target="beta"]').disabled).toBe(true);
  expect(button("[data-member-voice-send]").disabled).toBe(true);
  expect(api.sendMessage).not.toHaveBeenCalled();
  await act(async () =>
    useGroupStore.setState({ groupDoc: { group_id: "g1", state: "idle" } as never }),
  );
  expect(button("[data-member-voice-send]").disabled).toBe(true);
  await act(async () =>
    useGroupStore.setState({
      groupDoc: { group_id: "g1", state: "active", running: false } as never,
    }),
  );
  expect(button("[data-member-voice-send]").disabled).toBe(true);
  await act(async () =>
    useGroupStore.setState({
      groupDoc: { group_id: "g1", state: "active", running: true } as never,
    }),
  );
  expect(button("[data-member-voice-send]").disabled).toBe(false);
});

it("sends once when the send button is clicked twice in the same render", async () => {
  await startTrial();
  await act(async () => button('[data-member-voice-target="alpha"]').click());
  await speak("started", "t1");
  await speak("final", "t1", "only once");
  api.sendMessage.mockImplementation(recordedAnswer("e1"));
  await act(async () => {
    const send = button("[data-member-voice-send]");
    send.click();
    send.click();
  });
  expect(api.sendMessage).toHaveBeenCalledTimes(1);
});

it("checks access again at the moment of sending", async () => {
  await startTrial();
  await act(async () => button('[data-member-voice-target="alpha"]').click());
  await speak("started", "t1");
  await speak("final", "t1", "after downgrade");
  await act(async () => useUIStore.setState({ isWebAdmin: false }));
  await act(async () => button("[data-member-voice-send]").click());
  expect(api.sendMessage).not.toHaveBeenCalled();
  expect(text()).toContain("memberVoiceTrial.notAllowed");
});

it("reads the recorded message's status once to catch delivery that arrived before the stream", async () => {
  await startTrial();
  await act(async () => button('[data-member-voice-target="alpha"]').click());
  await speak("started", "t1");
  await speak("final", "t1", "early");
  api.fetchLedgerStatuses.mockResolvedValueOnce({
    ok: true,
    result: {
      statuses: {
        e3: {
          obligation_status: {
            alpha: { delivery_state: "accepted", delivery_evidence: "channel_accepted" },
          },
        },
      },
    },
  });
  api.sendMessage.mockImplementationOnce(recordedAnswer("e3"));
  await act(async () => button("[data-member-voice-send]").click());
  expect(api.fetchLedgerStatuses).toHaveBeenCalledWith("g1", ["e3"]);
  expect(text()).toContain("memberVoiceTrial.status.channel:Alpha");
});

it("stays away from a Group the user left while the call was connecting", async () => {
  await render(false);
  await act(async () => button("[data-member-voice-trial-start]").click());
  await render(false, "");
  await render(true, "");
  expect(text()).toContain("memberVoiceTrial.away");
  await speak("started", "t1");
  await speak("final", "t1", "not here");
  expect(document.querySelector("[data-member-voice-draft]")).toBeNull();
  await render(true, "g1");
  await act(async () => button('[data-member-voice-target="alpha"]').click());
  await speak("started", "t2");
  await speak("final", "t2", "here");
  expect(document.querySelector("[data-member-voice-draft]")).not.toBeNull();
});

it("keeps the status read's channel evidence over an older queued record in the stream", async () => {
  await startTrial();
  await act(async () => button('[data-member-voice-target="alpha"]').click());
  await speak("started", "t1");
  await speak("final", "t1", "early");
  let answerStatus: (value: unknown) => void = () => undefined;
  api.fetchLedgerStatuses.mockReturnValueOnce(new Promise((resolve) => (answerStatus = resolve)));
  api.sendMessage.mockImplementationOnce(recordedAnswer("e4"));
  await act(async () => button("[data-member-voice-send]").click());
  const clientId = api.sendMessage.mock.calls[0][5];
  // The stream still carries the message as queued for alpha.
  await act(async () =>
    useGroupStore.setState({
      chatByGroup: {
        g1: {
          events: [
            {
              id: "e4",
              kind: "chat.message",
              by: "user",
              group_id: "g1",
              data: { client_id: clientId, text: "early", to: ["alpha"] },
              _obligation_status: { alpha: { delivery_state: "claimed" } },
            },
          ],
        },
      } as never,
    }),
  );
  await act(async () =>
    answerStatus({
      ok: true,
      result: {
        statuses: {
          e4: {
            obligation_status: {
              alpha: { delivery_state: "accepted", delivery_evidence: "channel_accepted" },
            },
          },
        },
      },
    }),
  );
  expect(text()).toContain("memberVoiceTrial.status.channel:Alpha");
});

it("shows a segment it cannot send as selectable text, without a send button", async () => {
  await startTrial();
  await act(async () => button('[data-member-voice-target="alpha"]').click());
  await speak("final", undefined, "这一句没有 ID");
  const shown = document.querySelector("[data-member-voice-note-text]");
  expect(shown?.textContent).toBe("这一句没有 ID");
  expect(text()).toContain("memberVoiceTrial.note.no_id");
  expect(document.querySelector("[data-member-voice-draft]")).toBeNull();
  expect(document.querySelector("[data-member-voice-send]")).toBeNull();
});
