import { beforeEach, describe, expect, it } from "vite-plus/test";
import { useUIStore } from "./useUIStore";

describe("terminal reveal requests", () => {
  beforeEach(() => {
    useUIStore.setState({ chatSessions: {}, terminalReveal: null, terminalRevealNonce: 0 });
  });

  it("switches the Group to its terminal view at once and counts every request", () => {
    useUIStore.getState().setChatMobileSurface("g1", "files");
    useUIStore.getState().revealTerminal("g1", "actor-2");
    const first = useUIStore.getState();
    expect(first.chatSessions.g1).toMatchObject({
      workView: "terminals",
      mobileSurface: "messages",
    });
    expect(first.terminalReveal).toEqual({ groupId: "g1", actorId: "actor-2", nonce: 1 });
    useUIStore.getState().revealTerminal("g1", "actor-2");
    expect(useUIStore.getState().terminalReveal?.nonce).toBe(2);
    expect(useUIStore.getState().terminalRevealNonce).toBe(2);
  });

  it("ends only the request it was given, and keeps the count", () => {
    useUIStore.getState().revealTerminal("g1", "actor-2");
    useUIStore.getState().revealTerminal("g1", "actor-3");
    useUIStore.getState().clearTerminalReveal(1);
    expect(useUIStore.getState().terminalReveal?.actorId).toBe("actor-3");
    useUIStore.getState().clearTerminalReveal(2);
    expect(useUIStore.getState().terminalReveal).toBeNull();
    expect(useUIStore.getState().terminalRevealNonce).toBe(2);
  });

  it("cancels a waiting request when its Group goes to the messages, not another Group's", () => {
    useUIStore.getState().revealTerminal("g1", "actor-2");
    useUIStore.getState().setGroupWorkView("g2", "messages");
    expect(useUIStore.getState().terminalReveal?.groupId).toBe("g1");
    useUIStore.getState().setGroupWorkView("g1", "messages");
    expect(useUIStore.getState().terminalReveal).toBeNull();
    expect(useUIStore.getState().chatSessions.g1.workView).toBe("messages");
  });

  it("ignores a request without a Group or a member", () => {
    useUIStore.getState().revealTerminal("", "actor-2");
    useUIStore.getState().revealTerminal("g1", " ");
    expect(useUIStore.getState().terminalReveal).toBeNull();
    expect(useUIStore.getState().terminalRevealNonce).toBe(0);
    expect(useUIStore.getState().chatSessions).toEqual({});
  });
});
