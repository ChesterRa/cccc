// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import type { PageSoundResult } from "./player";

const player = vi.hoisted(() => ({
  probe: vi.fn<() => Promise<PageSoundResult>>(),
  play: vi.fn<(kind: string) => Promise<PageSoundResult>>(),
  preview: vi.fn<(both: boolean) => Promise<PageSoundResult>>(),
  stop: vi.fn(),
}));
vi.mock("./player", () => ({
  probePageSound: player.probe,
  playPageSound: player.play,
  previewPageSound: player.preview,
  stopPageSound: player.stop,
}));
const support = vi.hoisted(() => ({ value: "supported" as "supported" | "insecure" }));
vi.mock("./support", () => ({ pageSoundSupport: () => support.value }));

import {
  handlePageSoundAuthRequired,
  handlePageSoundEvent,
  handlePageSoundStreamOpen,
  pageSoundRuntime,
  resetPageSoundControllerForTests,
  testPageSound,
  usePageSoundController,
} from "./controller";
import { pageSoundEventKey, rememberPageSoundPlayed } from "./recent";
import {
  PAGE_SOUND_STORAGE_KEY,
  resetPageSoundPreferenceForTests,
  setPageSoundLevel,
} from "../../stores/pageSound";

type Entry = {
  callback: () => unknown;
  resolve: (v: unknown) => void;
  reject: (e: unknown) => void;
};

/** Web Locks for one lock name: one holder at a time, a queue, abortable requests. */
class FakeLocks {
  queue: Entry[] = [];
  held = false;
  requests = 0;
  request(_name: string, options: { signal?: AbortSignal }, callback: () => unknown) {
    this.requests += 1;
    return new Promise((resolve, reject) => {
      const entry = { callback, resolve, reject };
      options.signal?.addEventListener("abort", () => {
        const index = this.queue.indexOf(entry);
        if (index < 0) return;
        this.queue.splice(index, 1);
        reject(new DOMException("aborted", "AbortError"));
      });
      this.queue.push(entry);
      this.grant();
    });
  }
  /** Another page holds the lock until the returned function runs. */
  holdElsewhere(): () => void {
    let release = () => {};
    void this.request("other", {}, () => new Promise<void>((resolve) => (release = resolve)));
    return () => release();
  }
  private grant() {
    if (this.held) return;
    const entry = this.queue.shift();
    if (!entry) return;
    this.held = true;
    void Promise.resolve()
      .then(() => entry.callback())
      .then(
        (value) => {
          this.held = false;
          entry.resolve(value);
          this.grant();
        },
        (error) => {
          this.held = false;
          entry.reject(error);
          this.grant();
        },
      );
  }
}

function Controller({ allowed }: { allowed: boolean }) {
  usePageSoundController(allowed);
  return null;
}

let host: HTMLDivElement;
let root: Root;
let locks: FakeLocks;

const settle = () =>
  act(async () => {
    for (let i = 0; i < 10; i += 1) await Promise.resolve();
  });

async function mount(allowed = true) {
  await act(async () => root.render(<Controller allowed={allowed} />));
  await settle();
}

function trusted<T extends Event>(event: T): T {
  Object.defineProperty(event, "isTrusted", { value: true });
  return event;
}

const request = (id: string, group = "g1") => ({
  kind: "chat.message",
  id,
  group_id: group,
  user: "request",
});
const message = (id: string, group = "g1") => ({
  kind: "chat.message",
  id,
  group_id: group,
  user: "message",
});

beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  localStorage.clear();
  resetPageSoundPreferenceForTests();
  resetPageSoundControllerForTests();
  support.value = "supported";
  for (const fn of Object.values(player)) fn.mockReset();
  player.probe.mockResolvedValue("played");
  player.play.mockResolvedValue("played");
  player.preview.mockResolvedValue("played");
  locks = new FakeLocks();
  Object.defineProperty(navigator, "locks", { configurable: true, value: locks });
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
});

it("takes the lock once the silent probe plays, and only while a level is on", async () => {
  await mount();
  expect(player.probe).not.toHaveBeenCalled();
  expect(locks.requests).toBe(0);

  await act(async () => setPageSoundLevel("all"));
  await settle();
  expect(player.probe).toHaveBeenCalledOnce();
  expect(pageSoundRuntime()).toEqual({ leader: true, needsTest: false });

  await act(async () => setPageSoundLevel("off"));
  await settle();
  expect(pageSoundRuntime().leader).toBe(false);
  expect(player.stop).toHaveBeenCalled();
  expect(locks.held).toBe(false);
});

it("asks for a test when the browser refuses the probe, and retries on a click or key", async () => {
  player.probe.mockResolvedValue("blocked");
  setPageSoundLevel("requests_only");
  await mount();
  expect(pageSoundRuntime()).toEqual({ leader: false, needsTest: true });
  expect(locks.requests).toBe(0);

  // Not trusted, Escape and repeats do not grant activation: no probe.
  document.dispatchEvent(new MouseEvent("click", { bubbles: true }));
  document.dispatchEvent(trusted(new KeyboardEvent("keydown", { key: "Escape" })));
  document.dispatchEvent(trusted(new KeyboardEvent("keydown", { key: "a", repeat: true })));
  expect(player.probe).toHaveBeenCalledOnce();

  document.dispatchEvent(trusted(new KeyboardEvent("keydown", { key: "a" })));
  await settle();
  expect(player.probe).toHaveBeenCalledTimes(2);
  expect(pageSoundRuntime()).toEqual({ leader: false, needsTest: true });

  player.probe.mockResolvedValue("played");
  document.dispatchEvent(trusted(new MouseEvent("click", { bubbles: true })));
  await settle();
  expect(pageSoundRuntime()).toEqual({ leader: true, needsTest: false });
});

it("Test sound previews both sounds, or the request sound alone, and a played test takes the lock", async () => {
  player.probe.mockResolvedValue("blocked");
  setPageSoundLevel("all");
  await mount();
  testPageSound();
  await settle();
  expect(player.preview).toHaveBeenLastCalledWith(true);
  expect(pageSoundRuntime()).toEqual({ leader: true, needsTest: false });

  setPageSoundLevel("requests_only");
  testPageSound();
  expect(player.preview).toHaveBeenLastCalledWith(false);

  // Off previews both and takes no lock.
  await act(async () => setPageSoundLevel("off"));
  await settle();
  testPageSound();
  await settle();
  expect(player.preview).toHaveBeenLastCalledWith(true);
  expect(pageSoundRuntime().leader).toBe(false);
});

it("waits behind another page and takes over when that page lets go", async () => {
  const releaseOther = locks.holdElsewhere();
  setPageSoundLevel("all");
  await mount();
  expect(pageSoundRuntime().leader).toBe(false);
  expect(locks.queue).toHaveLength(1);

  releaseOther();
  await settle();
  expect(pageSoundRuntime().leader).toBe(true);
});

it("leaves the queue when the page is frozen and rejoins on resume", async () => {
  const releaseOther = locks.holdElsewhere();
  setPageSoundLevel("all");
  await mount();
  expect(locks.queue).toHaveLength(1);

  document.dispatchEvent(new Event("freeze"));
  await settle();
  expect(locks.queue).toHaveLength(0);
  releaseOther();
  await settle();
  expect(pageSoundRuntime().leader).toBe(false);

  document.dispatchEvent(new Event("resume"));
  await settle();
  expect(pageSoundRuntime().leader).toBe(true);
});

it("rereads the level when the lock is granted", async () => {
  const releaseOther = locks.holdElsewhere();
  setPageSoundLevel("all");
  await mount();
  // Another page turned it off; its storage event has not arrived yet.
  localStorage.setItem(PAGE_SOUND_STORAGE_KEY, "off");
  releaseOther();
  await settle();
  expect(pageSoundRuntime().leader).toBe(false);
  expect(locks.held).toBe(false);
});

it("plays requests at both levels and ordinary messages only for all", async () => {
  setPageSoundLevel("requests_only");
  await mount();
  handlePageSoundEvent(message("m1"));
  handlePageSoundEvent({ kind: "actor.start", id: "x", group_id: "g1" });
  handlePageSoundEvent(request("r1"));
  expect(player.play.mock.calls).toEqual([["request"]]);

  setPageSoundLevel("all");
  handlePageSoundEvent(message("m2"));
  expect(player.play.mock.calls).toEqual([["request"], ["message"]]);
});

it("plays a message once, also when another page already played it", async () => {
  setPageSoundLevel("all");
  await mount();
  handlePageSoundEvent(request("r1"));
  handlePageSoundEvent(request("r1")); // still starting
  await settle();
  handlePageSoundEvent(request("r1")); // recorded as played
  expect(player.play).toHaveBeenCalledOnce();

  rememberPageSoundPlayed(pageSoundEventKey("g1", "r2"));
  handlePageSoundEvent(request("r2"));
  expect(player.play).toHaveBeenCalledOnce();

  // A copied Group repeats event IDs; the Group keeps them apart.
  handlePageSoundEvent(request("r1", "g2"));
  expect(player.play).toHaveBeenCalledTimes(2);
});

it("a blocked sound gives up the lock and asks for a test", async () => {
  setPageSoundLevel("all");
  await mount();
  player.play.mockResolvedValue("blocked");
  handlePageSoundEvent(request("r1"));
  await settle();
  expect(pageSoundRuntime()).toEqual({ leader: false, needsTest: true });
  expect(locks.held).toBe(false);
  // Not recorded, so a page that takes over can still play it.
  player.play.mockResolvedValue("played");
  expect(localStorage.getItem("cccc-page-sound-recent")).toBeNull();
});

it("records nothing for a sound whose page lost the lock before it started", async () => {
  setPageSoundLevel("all");
  await mount();
  let finish: (result: PageSoundResult) => void = () => {};
  player.play.mockReturnValue(new Promise((resolve) => (finish = resolve)));
  handlePageSoundEvent(request("r1"));
  await act(async () => setPageSoundLevel("off"));
  finish("played");
  await settle();
  expect(localStorage.getItem("cccc-page-sound-recent")).toBeNull();
  expect(pageSoundRuntime().leader).toBe(false);
});

it("stops after auth_required until the stream opens again", async () => {
  setPageSoundLevel("all");
  await mount();
  expect(pageSoundRuntime().leader).toBe(true);
  handlePageSoundAuthRequired();
  await settle();
  expect(pageSoundRuntime().leader).toBe(false);
  // Other changes do not rejoin while access is refused.
  await act(async () => setPageSoundLevel("requests_only"));
  await settle();
  expect(pageSoundRuntime().leader).toBe(false);

  handlePageSoundStreamOpen();
  await settle();
  expect(pageSoundRuntime().leader).toBe(true);
});

it("takes no part on a page that may not use it or cannot", async () => {
  setPageSoundLevel("all");
  await mount(false);
  expect(player.probe).not.toHaveBeenCalled();
  expect(locks.requests).toBe(0);

  support.value = "insecure";
  await mount(true);
  expect(player.probe).not.toHaveBeenCalled();
  expect(locks.requests).toBe(0);
});

it("drops a silent probe still running when the sound is turned off", async () => {
  let finish: (result: PageSoundResult) => void = () => {};
  player.probe.mockReturnValueOnce(new Promise((resolve) => (finish = resolve)));
  setPageSoundLevel("all");
  await mount();
  await act(async () => setPageSoundLevel("off"));
  finish("blocked");
  await settle();
  expect(pageSoundRuntime()).toEqual({ leader: false, needsTest: false });

  await act(async () => setPageSoundLevel("all"));
  await settle();
  expect(player.probe).toHaveBeenCalledTimes(2);
  expect(pageSoundRuntime().leader).toBe(true);
});

it("retries a failed probe on the next gesture without asking for a test", async () => {
  player.probe.mockResolvedValueOnce("failed");
  setPageSoundLevel("all");
  await mount();
  expect(pageSoundRuntime()).toEqual({ leader: false, needsTest: false });
  document.dispatchEvent(trusted(new MouseEvent("click", { bubbles: true })));
  await settle();
  expect(player.probe).toHaveBeenCalledTimes(2);
  expect(pageSoundRuntime().leader).toBe(true);
});

it("keeps a message started again after the page took the lock back", async () => {
  setPageSoundLevel("all");
  await mount();
  let first: (result: PageSoundResult) => void = () => {};
  let second: (result: PageSoundResult) => void = () => {};
  player.play
    .mockReturnValueOnce(new Promise((resolve) => (first = resolve)))
    .mockReturnValueOnce(new Promise((resolve) => (second = resolve)));
  handlePageSoundEvent(request("r1"));
  await act(async () => setPageSoundLevel("off"));
  await act(async () => setPageSoundLevel("all"));
  await settle();
  expect(pageSoundRuntime().leader).toBe(true);
  handlePageSoundEvent(request("r1"));
  expect(player.play).toHaveBeenCalledTimes(2);

  first("played");
  await settle();
  second("played");
  await settle();
  expect(JSON.parse(localStorage.getItem("cccc-page-sound-recent") ?? "[]")).toEqual([
    pageSoundEventKey("g1", "r1"),
  ]);
});
