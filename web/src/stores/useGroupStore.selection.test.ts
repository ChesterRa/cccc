import { beforeEach, describe, expect, it } from "vite-plus/test";

import type { Actor } from "../types";
import { useComposerStore } from "./useComposerStore";
import { useFormStore } from "./useFormStore";
import { useGroupStore } from "./useGroupStore";
import { useModalStore } from "./useModalStore";

describe("group selection", () => {
  const actors: Actor[] = [
    { id: "implementer", role: "peer", runtime: "codex", runner: "headless", running: true },
  ];

  beforeEach(() => {
    useGroupStore.setState({
      selectedGroupId: "g_active",
      actors,
      selectedGroupActorsHydrating: false,
      selectedGroupActorStatusProvisional: false,
    });
    useComposerStore.setState({ activeGroupId: "g_active", destGroupId: "g_active" });
  });

  it("does not re-enter actor hydration when the active group is selected again", () => {
    useGroupStore.getState().setSelectedGroupId("g_active");

    const state = useGroupStore.getState();
    expect(state.selectedGroupId).toBe("g_active");
    expect(state.actors).toBe(actors);
    expect(state.selectedGroupActorsHydrating).toBe(false);
    expect(state.selectedGroupActorStatusProvisional).toBe(false);
  });

  it.each(["g_other", ""])("retires Group-bound forms before switching to %s", (next) => {
    const modal = useModalStore.getState();
    const form = useFormStore.getState();
    try {
      modal.openModal("groupEdit");
      modal.openExistingSessions("g_active");
      modal.setEditingActor(actors[0]);
      form.setNewActorId("newbie");
      form.setNewActorNotes("only for the current Group");
      useGroupStore.getState().setSelectedGroupId("g_active");
      expect(useModalStore.getState().modals.groupEdit).toBe(true);
      expect(useModalStore.getState().editingActor).toBe(actors[0]);
      expect(useFormStore.getState().newActorId).toBe("newbie");
      useGroupStore.getState().setSelectedGroupId(next);
      expect(useModalStore.getState()).toMatchObject({
        modals: { groupEdit: false, addActor: false },
        editingActor: null,
        existingSessionsGroupId: null,
      });
      expect(useFormStore.getState()).toMatchObject({ newActorId: "", newActorNotes: "" });
    } finally {
      useModalStore.setState(modal, true);
      useFormStore.setState(form, true);
    }
  });

  it("still repairs composer ownership during an idempotent group selection", () => {
    useComposerStore.setState({ activeGroupId: "g_stale", destGroupId: "g_stale" });

    useGroupStore.getState().setSelectedGroupId("g_active");

    expect(useComposerStore.getState().activeGroupId).toBe("g_active");
    expect(useComposerStore.getState().destGroupId).toBe("g_active");
    expect(useGroupStore.getState().selectedGroupActorsHydrating).toBe(false);
    expect(useGroupStore.getState().selectedGroupActorStatusProvisional).toBe(false);
  });

  it("clears a running observation the daemon could no longer make, and restores it later", () => {
    useGroupStore.setState({
      actors: [
        {
          ...actors[0],
          runtime_state_source: "managed_session",
          runner_effective: "headless",
          effective_runtime: "codex",
          runtime_session_status: "bound",
          runtime_confirmation_required: false,
        },
      ],
    });
    const store = useGroupStore.getState();
    store.updateActorActivity(
      [
        {
          id: "implementer",
          effective_working_state: "unknown",
          effective_working_reason: "runtime_owner_unavailable",
          runtime_observation_error: "session owner could not confirm this member",
        },
      ],
      "g_active",
    );
    let actor = useGroupStore.getState().actors[0];
    // Everything the daemon leaves out of an agent it cannot observe goes, not only running.
    for (const key of [
      "running",
      "runtime_state_source",
      "runner_effective",
      "effective_runtime",
      "runtime_session_status",
      "runtime_confirmation_required",
    ]) {
      expect(actor).not.toHaveProperty(key);
    }
    expect(actor.runtime_observation_error).toBe("session owner could not confirm this member");

    store.updateActorActivity(
      [{ id: "implementer", running: true, effective_working_state: "idle" }],
      "g_active",
    );
    actor = useGroupStore.getState().actors[0];
    expect(actor.running).toBe(true);
    expect(actor.runtime_observation_error).toBeUndefined();
  });

  it("drops what described a process once it is reported stopped, keeping a native session's source", () => {
    const process = {
      runtime: "web_model",
      running: true,
      runner_effective: "pty",
      effective_runtime: "claude",
      effective_runtime_mode: "default",
    };
    useGroupStore.setState({
      actors: [
        { ...actors[0], ...process, runtime_state_source: "managed_session" },
        { ...actors[0], ...process, id: "native", runtime_state_source: "external_session" },
      ],
    });
    useGroupStore.getState().updateActorActivity(
      ["implementer", "native"].map((id) => ({ id, running: false })),
      "g_active",
    );
    const [stopped, native] = useGroupStore.getState().actors;
    expect(stopped.running).toBe(false);
    for (const key of [
      "runtime_state_source",
      "runner_effective",
      "effective_runtime",
      "effective_runtime_mode",
    ]) {
      expect(stopped).not.toHaveProperty(key);
    }
    // The saved runtime is all that is left to name it.
    expect(stopped.runtime).toBe("web_model");
    expect(native.runtime_state_source).toBe("external_session");
    expect(native.effective_runtime).toBe("claude");
  });

  it("replaces the Group's running observation when the daemon reports it unobservable", () => {
    const observed = {
      lifecycle_state: "active",
      runtime_running: true,
      running_actor_count: 2,
      has_running_foreman: true,
    };
    useGroupStore.setState({
      groups: [{ group_id: "g_active", running: true, state: "active", runtime_status: observed }],
      groupDoc: { group_id: "g_active", running: true, state: "active", runtime_status: observed },
    });

    useGroupStore
      .getState()
      .updateGroupRuntimeState("g_active", { lifecycle_state: "active", available: false });

    const { groups, groupDoc } = useGroupStore.getState();
    const unobservable = { lifecycle_state: "active", available: false };
    expect(groups[0].runtime_status).toEqual(unobservable);
    expect(groups[0].running).toBeUndefined();
    expect(groupDoc?.runtime_status).toEqual(unobservable);
    expect(groupDoc?.running).toBeUndefined();
  });

  it("follows a Web Model member's delivery attention until a report clears it", () => {
    const base = {
      id: "chatgpt",
      running: true,
      effective_working_state: "idle",
      effective_working_updated_at: "2026-12-06T05:00:00Z",
    };
    useGroupStore.setState({
      actors: [{ id: "chatgpt", role: "peer", runtime: "web_model", running: true }],
    });
    const store = useGroupStore.getState();
    const attention = () => useGroupStore.getState().actors[0].web_model_delivery_attention;

    store.updateActorActivity([{ ...base, web_model_delivery_attention: "ambiguous" }], "g_active");
    expect(attention()).toBe("ambiguous");

    // A terminal-only event carries no delivery state and must leave it alone.
    store.updateActorActivity([{ id: "chatgpt" }], "g_active", true);
    expect(attention()).toBe("ambiguous");

    // An update that does not report the field keeps it as well.
    store.updateActorActivity([{ ...base, idle_seconds: 5 }], "g_active");
    expect(attention()).toBe("ambiguous");

    store.updateActorActivity([{ ...base, web_model_delivery_attention: null }], "g_active");
    expect(attention()).toBeNull();
  });

  it("ignores actor activity delivered by the previous group after selection changes", () => {
    useGroupStore
      .getState()
      .updateActorActivity(
        [{ id: "implementer", running: false, effective_working_state: "stopped" }],
        "g_previous",
      );

    expect(useGroupStore.getState().actors).toBe(actors);
    expect(useGroupStore.getState().actors[0].running).toBe(true);
  });
});
