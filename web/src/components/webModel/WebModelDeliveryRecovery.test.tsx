// @vitest-environment happy-dom
import { act, StrictMode } from "react";
import type { Actor } from "../../types";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
const mocks = vi.hoisted(() => ({ load: vi.fn(), resume: vi.fn() }));
vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
vi.mock("../../services/api", () => ({
  fetchWebModelBrowserSurfaceSession: (...a: unknown[]) => mocks.load(...a),
  resumeWebModelBrowserDelivery: (...a: unknown[]) => mocks.resume(...a),
  getWebModelBrowserSurfaceWebSocketUrl: (g: string, a: string) => `ws://fixture/${g}/${a}`,
}));
vi.mock("../browser/ProjectedBrowserSurfacePanel", () => ({
  ProjectedBrowserSurfacePanel: ({ sessionIdentity }: { sessionIdentity: string }) => (
    <div data-browser={sessionIdentity} />
  ),
}));
import { GroupDeliveryRecovery, WebModelDeliveryRecovery } from "./WebModelDeliveryRecovery";
import { GroupDeliveryContext, useGroupDeliveryBatches } from "./groupDeliveryBatches";
import { useUIStore } from "../../stores";
const prefix = "webModelDelivery.recovery.";
describe("message-local delivery recovery", () => {
  let host: HTMLDivElement, root: ReturnType<typeof createRoot>;
  const props = () => ({
    groupId: "g_one",
    actorLabel: "P0",
    isDark: false,
    status: {
      state: "ambiguous" as const,
      actorId: "P0",
      deliveryId: "batch-one",
      updatedAt: "",
      detail: "",
    },
  });
  const response = (deliveryId = "batch-one", state = "ambiguous") => ({
    ok: true,
    result: {
      browser_session: {
        last_delivery_id: deliveryId,
        last_delivery_status: state,
        can_resume_delivery: state === "ambiguous",
      },
      browser_surface: { active: true },
    },
  });
  const button = (key: string) =>
    [...document.querySelectorAll("button")].find((b) => b.textContent === prefix + key)!;
  beforeEach(() => {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    vi.clearAllMocks();
    host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);
    mocks.load.mockResolvedValue(response());
    mocks.resume.mockResolvedValue(response("batch-one", "resolved"));
    useUIStore.setState({ isWebAdmin: true, webReadOnly: false });
  });
  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
  });
  async function open() {
    await act(async () => root.render(<WebModelDeliveryRecovery {...props()} />));
    expect(mocks.load).not.toHaveBeenCalled();
    await act(async () => button("open").click());
  }
  it("observes only after the visible action and resumes the exact Actor and batch", async () => {
    await open();
    expect(mocks.load).toHaveBeenCalledWith("g_one", "P0", { inspect: false });
    expect(document.querySelector('[data-browser="g_one/P0"]')).not.toBeNull();
    expect(mocks.resume).not.toHaveBeenCalled();
    await act(async () => button("resume").click());
    expect(mocks.resume).toHaveBeenCalledExactlyOnceWith("g_one", "P0", "batch-one");
    expect(button("resume").disabled).toBe(true);
    expect(document.body.textContent).toContain(prefix + "resolved");
  });
  it("does not release a newer pending delivery through an old message", async () => {
    mocks.load.mockResolvedValue(response("batch-two"));
    await open();
    expect(button("resume").disabled).toBe(true);
    expect(document.body.textContent).toContain(prefix + "changed");
    await act(async () => button("resume").click());
    expect(mocks.resume).not.toHaveBeenCalled();
  });
  it("disables manual continuation after automatic confirmation", async () => {
    mocks.load.mockResolvedValue(response("batch-one", "submitted"));
    await open();
    expect(button("resume").disabled).toBe(true);
    expect(document.body.textContent).toContain(prefix + "resolved");
    expect(mocks.resume).not.toHaveBeenCalled();
  });
  it("keeps the dialog and failure visible when the composer still has a draft", async () => {
    mocks.resume.mockResolvedValue({
      ok: false,
      error: { message: "Send or clear the draft first" },
    });
    await open();
    await act(async () => button("resume").click());
    expect(document.querySelector('[role="alert"]')?.textContent).toContain("Send or clear");
    expect(document.querySelector('[role="dialog"]')).not.toBeNull();
    expect(button("resume").disabled).toBe(false);
  });
  it("offers no recovery to a reader who is not this Web's administrator", async () => {
    for (const isWebAdmin of [false, null]) {
      await act(async () => useUIStore.setState({ isWebAdmin }));
      await act(async () => root.render(<WebModelDeliveryRecovery {...props()} />));
      expect(button("open")).toBeUndefined();
    }
    // An administrator session on a read-only Web cannot act either.
    await act(async () => useUIStore.setState({ isWebAdmin: true, webReadOnly: true }));
    await act(async () => root.render(<WebModelDeliveryRecovery {...props()} />));
    expect(button("open")).toBeUndefined();
    expect(mocks.load).not.toHaveBeenCalled();
  });
  it("offers no recovery for a batch the member's target has resolved or moved past", async () => {
    const closed = { ...props().status, recoveryClosed: true };
    await act(async () => root.render(<WebModelDeliveryRecovery {...props()} status={closed} />));
    expect(button("open")).toBeUndefined();
    expect(mocks.load).not.toHaveBeenCalled();
  });
  it("does not expose control or start observers in read-only mode", async () => {
    await act(async () => root.render(<WebModelDeliveryRecovery {...props()} readOnly />));
    expect(button("open")).toBeUndefined();
    expect(mocks.load).not.toHaveBeenCalled();
  });

  const member = (id = "P0", generation = "original"): Actor => ({
    id,
    generation,
    runtime: "web_model",
    web_model_delivery_attention: "ambiguous",
  });
  const current = (id = "batch-one", events = ["msg"]) => ({
    ok: true,
    result: {
      browser_surface: { active: true },
      browser_session: {
        ...response(id).result.browser_session,
        delivery_target: { kind: "existing_chat" },
        last_event_ids: events,
      },
    },
  });

  function Rows({
    actors = [member()],
    groupId = "g_one",
    eventIds = ["msg"],
    readOnly = false,
    status = props().status,
  }: {
    actors?: Actor[];
    groupId?: string;
    eventIds?: string[];
    readOnly?: boolean;
    status?: ReturnType<typeof props>["status"] & { recoveryClosed?: boolean };
  }) {
    const context = useGroupDeliveryBatches(groupId, actors, readOnly);
    return (
      <GroupDeliveryContext.Provider value={context}>
        {eventIds.map((eventId) =>
          actors.map(({ id }) => (
            <div key={eventId + id} data-target={eventId + id}>
              <GroupDeliveryRecovery
                eventId={eventId}
                actorId={id}
                actorLabel={id}
                isDark={false}
                groupId={groupId}
                readOnly={readOnly}
                status={status}
              />
            </div>
          )),
        )}
      </GroupDeliveryContext.Provider>
    );
  }
  const targets = () =>
    [...host.querySelectorAll("button")].map((b) => b.parentElement?.dataset.target);

  it("shares one lookup per alert through list changes and row remounts", async () => {
    const history = Array.from({ length: 100 }, (_, i) => "old" + i);
    mocks.load.mockResolvedValue(current());
    const show = (eventIds: string[]) =>
      act(async () => {
        root.render(
          <StrictMode>
            <Rows eventIds={eventIds} />
          </StrictMode>,
        );
      });
    await show(history);
    expect(targets()).toEqual([]);
    await show([...history, "msg"]);
    expect(targets()).toEqual(["msgP0"]);
    await show([]);
    await show(["msg"]);
    expect(targets()).toEqual(["msgP0"]);
    expect(mocks.load).toHaveBeenCalledExactlyOnceWith("g_one", "P0", { inspect: false });
  });

  it("does not load a batch without a matching alert and a writable administrator", async () => {
    await act(async () =>
      root.render(<Rows actors={[{ ...member(), web_model_delivery_attention: null }]} />),
    );
    await act(async () =>
      root.render(<Rows actors={[{ ...member(), runtime: "chatgpt_dots" }]} />),
    );
    await act(async () => root.render(<Rows readOnly />));
    await act(async () => useUIStore.setState({ isWebAdmin: false }));
    await act(async () => root.render(<Rows />));
    expect(mocks.load).not.toHaveBeenCalled();
    expect(targets()).toEqual([]);
  });

  it("checks the projected batch too and drops it on release or loss of access", async () => {
    mocks.load.mockResolvedValue(current());
    await act(async () =>
      root.render(<Rows status={{ ...props().status, deliveryId: "different" }} />),
    );
    expect(targets()).toEqual([]);
    await act(async () =>
      root.render(<Rows status={{ ...props().status, recoveryClosed: true }} />),
    );
    expect(targets()).toEqual([]);
    await act(async () => root.render(<Rows />));
    expect(targets()).toEqual(["msgP0"]);
    await act(async () =>
      root.render(<Rows actors={[{ ...member(), web_model_delivery_attention: null }]} />),
    );
    expect(targets()).toEqual([]);
    await act(async () => root.render(<Rows />));
    expect(mocks.load).toHaveBeenCalledTimes(2);
    expect(targets()).toEqual(["msgP0"]);
    await act(async () => useUIStore.setState({ webReadOnly: true }));
    expect(targets()).toEqual([]);
  });

  it("discards a late response after a member is replaced or the group changes", async () => {
    let finish!: (value: ReturnType<typeof current>) => void;
    mocks.load
      .mockImplementationOnce(
        () =>
          new Promise((resolve) => {
            finish = resolve;
          }),
      )
      .mockRejectedValueOnce(new Error("unavailable"))
      .mockResolvedValueOnce(current("batch-two"));
    await act(async () => root.render(<Rows />));
    await act(async () => root.render(<Rows actors={[member("P0", "new")]} />));
    await act(async () => finish(current()));
    expect(targets()).toEqual([]);
    await act(async () => root.render(<Rows groupId="g_two" />));
    expect(mocks.load).toHaveBeenCalledTimes(3);
    expect(targets()).toEqual([]);
  });

  it("rechecks message membership when the recovery dialog opens", async () => {
    mocks.load
      .mockResolvedValueOnce(current())
      .mockResolvedValue(current("batch-one", ["another"]));
    await act(async () => root.render(<Rows />));
    await act(async () => button("openFor").click());
    expect(button("resume").disabled).toBe(true);
    expect(mocks.resume).not.toHaveBeenCalled();
  });

  it("allows checking while completion is pending but cannot release until the dialog verifies it", async () => {
    const pending = current();
    pending.result.browser_session.can_resume_delivery = false;
    mocks.load.mockResolvedValue(pending);
    await act(async () => root.render(<Rows />));
    expect(mocks.load).toHaveBeenCalledTimes(1);
    await act(async () => button("openFor").click());
    expect(button("resume").disabled).toBe(true);
    expect(mocks.resume).not.toHaveBeenCalled();
    await act(async () => button("resume").click());
    expect(mocks.resume).not.toHaveBeenCalled();
    mocks.load.mockResolvedValue(current());
    const close = [...document.querySelectorAll("button")].find(
      (b) => b.textContent === "common:close",
    );
    await act(async () => close!.click());
    await act(async () => button("openFor").click());
    expect(button("resume").disabled).toBe(false);
  });

  it("never offers a retained batch from a conversation that is no longer bound", async () => {
    const old = current();
    old.result.browser_session.delivery_target.kind = "none";
    old.result.browser_session.can_resume_delivery = false;
    mocks.load.mockResolvedValue(old);
    await act(async () => root.render(<Rows />));
    expect(mocks.load).toHaveBeenCalledTimes(1);
    expect(targets()).toEqual([]);
  });

  it("resumes only the selected member and removes its actions for the entire batch", async () => {
    mocks.load.mockImplementation((_group, actor) =>
      Promise.resolve(actor === "P0" ? current() : current("other-batch", ["msg", "next"])),
    );
    mocks.resume.mockResolvedValue(response("other-batch", "resolved"));
    await act(async () =>
      root.render(<Rows actors={[member(), member("P1")]} eventIds={["msg", "next"]} />),
    );
    expect(mocks.load).toHaveBeenCalledTimes(2);
    expect(targets()).toEqual(["msgP0", "msgP1", "nextP1"]);
    await act(async () =>
      host.querySelector<HTMLButtonElement>('[data-target="msgP1"] button')!.click(),
    );
    await act(async () => button("resume").click());
    expect(mocks.resume).toHaveBeenCalledExactlyOnceWith("g_one", "P1", "other-batch");
    expect(targets()).toEqual(["msgP0"]);
    expect(document.body.textContent).toContain(prefix + "resolved");
  });
});
